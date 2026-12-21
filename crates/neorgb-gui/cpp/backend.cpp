#include "backend.h"

#include <QJSEngine>
#include <QJSValue>
#include <QJSValueIterator>
#include <QApplication>
#include <QClipboard>
#include <QFileInfo>
#include <QJsonArray>
#include <QJsonDocument>
#include <QJsonObject>
#include <QLocalSocket>
#include <QStandardPaths>
#include <QWindow>
#include <stdio.h>

static const char *UNIT = "neorgbd.service";
static const char *FAN_UNIT = "neorgb-cooling.service";

static QString take(char *p)
{
    QString s = QString::fromUtf8(p);
    neorgb_free(p);
    return s;
}

// Scalars are no JSON documents for Qt, so wrap the text in an array.
static QVariant fromJson(const char *json)
{
    return QJsonDocument::fromJson("[" + QByteArray(json) + "]").array().at(0).toVariant();
}

static QByteArray toJson(const QVariant &v)
{
    // an object written in QML arrives wrapped in a QJSValue, which QJsonValue turns into nothing
    QJsonValue j = QJsonValue::fromVariant(v.userType() == qMetaTypeId<QJSValue>() ? v.value<QJSValue>().toVariant() : v);
    return j.isObject() ? QJsonDocument(j.toObject()).toJson(QJsonDocument::Compact) : QByteArray("{}");
}

void Store::setEngine(QJSEngine *engine)
{
    m_engine = engine;
    m_parse = engine->globalObject().property("JSON").property("parse");
    for (auto it = waiting.cbegin(); it != waiting.cend(); ++it)
        set(it.key(), it.value());
    waiting.clear();
}

QJSValue Store::parse(const QString &json) const
{
    return m_parse.call({QJSValue(json)});
}

void Store::set(const QString &key, const QString &json)
{
    if (!m_engine) {
        waiting.insert(key, json);
        return;
    }
    d.insert(key, parse(json));
    static const bool trace = qEnvironmentVariableIsSet("NEORGB_TRACE_STORE");   // dev helper
    if (trace)
        fprintf(stderr, "store: %s changed\n", qPrintable(key));
    QMetaObject::invokeMethod(this, (key + "Changed").toLatin1().constData());
}

QString Translator::translate(const char *, const char *source, const char *, int) const
{
    return take(neorgb_translate(core, source));
}

void onEvent(void *ctx, int kind, const char *a, const char *b)
{
    static_cast<Backend *>(ctx)->handleEvent(kind, QString::fromUtf8(a), QString::fromUtf8(b));
}

Backend::Backend(QObject *parent) : QObject(parent), m_settings("neorgb", "NeoRGB")
{
    m_scrollSpeed = qBound(10, m_settings.value("scrollSpeed", 100).toInt(), 500);
    // language: NEORGB_LANG (screenshots, tests) > saved choice > ask on first start
    QByteArray forced = qgetenv("NEORGB_LANG"), saved = m_settings.value("language").toString().toUtf8();
    bool german = QLocale::system().language() == QLocale::German;
    m_core = neorgb_core_new(forced.constData(), saved.constData(), german);
    m_translator = new Translator(m_core, this);
    QApplication::instance()->installTranslator(m_translator);
    m_store = new Store(this);   // a parent keeps QML's GC from claiming it

    m_sock = new QLocalSocket(this);
    connect(m_sock, &QLocalSocket::readyRead, this, &Backend::read);
    connect(m_sock, &QLocalSocket::connected, this, &Backend::onConnected);
    connect(m_sock, &QLocalSocket::disconnected, this, &Backend::onDisconnected);
    connect(m_sock, &QLocalSocket::errorOccurred, this, [this] { onDisconnected(); });

    auto timer = [this](int ms, void (Backend::*fn)()) {
        auto *t = new QTimer(this);
        t->setInterval(ms);
        connect(t, &QTimer::timeout, this, fn);
        return t;
    };
    m_tState = timer(1000, &Backend::pollState);
    m_tFrame = timer(66, &Backend::pollFrame);
    m_tHist = timer(5000, &Backend::pollHistory);
    m_tRetry = timer(2000, &Backend::connectToService);
    m_tRetry->start();
    connectToService();
}

Backend::~Backend()
{
    delete m_translator;   // while the core it asks is still there
    neorgb_core_free(m_core);
}

// ---------------------------------------------------------- connection
void Backend::connectToService()
{
    if (m_sock->state() == QLocalSocket::UnconnectedState)
        m_sock->connectToServer(take(neorgb_socket_path()));
}

void Backend::onConnected()
{
    m_connected = true;
    setMode("");
    emit connectedChanged();
    m_tState->start();
    m_tHist->start();
    if (m_preview)
        m_tFrame->start();
    pollState();
    pollHistory();
}

void Backend::onDisconnected()
{
    if (m_connected) {
        m_connected = false;
        emit connectedChanged();
    }
    neorgb_reset(m_core);
    m_tState->stop();
    m_tFrame->stop();
    m_tHist->stop();
    if (m_quitThenStart) {
        m_quitThenStart = false;
        QTimer::singleShot(500, this, &Backend::startDaemon);
    }
}

void Backend::setMode(const QString &mode)
{
    if (mode != m_mode) {
        m_mode = mode;
        emit serviceModeChanged();
    }
}

void Backend::send(const char *method, const QVariant &params, const char *tag)
{
    if (!m_connected)
        return;
    char *line = neorgb_request(m_core, method, toJson(params).constData(), tag);
    m_sock->write(line);
    neorgb_free(line);
}

void Backend::read()
{
    QByteArray data = m_sock->readAll();
    neorgb_feed(m_core, data.constData(), data.size(), onEvent, this);
}

void Backend::handleEvent(int kind, const QString &a, const QString &b)
{
    switch (kind) {
    case NEO_EV_STORE:
        m_store->set(a, b);
        break;
    case NEO_EV_STATE:
        m_state = a.toUtf8();
        emit stateChanged();
        break;
    case NEO_EV_FRAME:
        if (m_frame.isUndefined())
            break;   // no engine yet
        m_frame = m_store->parse(a);
        emit frameChanged();
        break;
    case NEO_EV_HISTORY: {
        if (m_history.isUndefined())
            break;
        // a new object, so that bindings on backend.history see the change
        QJSValue h = m_store->parse("{}");
        QJSValueIterator it(m_history);
        while (it.next())
            h.setProperty(it.name(), it.value());
        h.setProperty(a, m_store->parse(b));
        m_history = h;
        emit historyChanged();
        break;
    }
    case NEO_EV_MUTATED:
        QTimer::singleShot(60, this, &Backend::pollState);
        break;
    case NEO_EV_TOAST:
        emit toast(a);
        break;
    }
}

void Backend::setEngine(QJSEngine *engine)
{
    m_store->setEngine(engine);
    m_frame = m_store->parse("{}");
    m_history = m_store->parse("{}");
}

QVariant Backend::state() const
{
    return fromJson(m_state.constData());
}

void Backend::pollState()
{
    if (!neorgb_pending(m_core, "state"))
        send("state");
}

void Backend::pollFrame()
{
    if (!neorgb_pending(m_core, "frame"))
        send("frame");
}

void Backend::pollHistory()
{
    for (const char *sid : {"liquid", "cpu", "gpu"})
        send("history", QVariantMap{{"sensor", sid}, {"seconds", 600}}, ("history:" + QByteArray(sid)).constData());
}

// ------------------------------------------------------------- for QML
void Backend::call(const QString &method, const QVariant &params)
{
    send(method.toUtf8().constData(), params, "mutate");
}

QString Backend::paramsText(const QVariant &params) const
{
    return QString::fromUtf8(toJson(params));
}

void Backend::setPreview(bool on)
{
    m_preview = on;
    if (on && m_connected)
        m_tFrame->start();
    else
        m_tFrame->stop();
}

void Backend::copyText(const QString &text)
{
    QApplication::clipboard()->setText(text);
    emit toast(t("Copied"));
}

void Backend::setScrollSpeed(int percent)
{
    percent = qBound(10, percent, 500);
    if (percent == m_scrollSpeed)
        return;
    m_scrollSpeed = percent;
    m_settings.setValue("scrollSpeed", percent);
    emit scrollSpeedChanged();
}

// ------------------------------------------------------------- language
QString Backend::t(const QString &text) const
{
    return take(neorgb_translate(m_core, text.toUtf8().constData()));
}

QString Backend::language() const
{
    return take(neorgb_language(m_core));
}

bool Backend::languageChosen() const
{
    return neorgb_language_chosen(m_core);
}

QVariant Backend::languages() const
{
    return fromJson(take(neorgb_languages_json()).toUtf8().constData());
}

QVariant Backend::keyNames() const
{
    return fromJson(take(neorgb_key_names_json()).toUtf8().constData());
}

QString Backend::version() const
{
    return take(neorgb_version());
}

void Backend::setLanguage(const QString &lang)
{
    int r = neorgb_set_language(m_core, lang.toUtf8().constData());
    if (!(r & 1))
        return;
    if (r & 2) {
        m_settings.setValue("language", lang);
        m_settings.sync();
    }
    if (r & 4)
        emit languageChanged();
}

// ------------------------------------------------------ service control
bool Backend::unitActive()
{
    if (QStandardPaths::findExecutable("systemctl").isEmpty())
        return false;
    return QProcess::execute("systemctl", {"--user", "is-active", "--quiet", UNIT}) == 0;
}

// Run `systemctl --user <verb> neorgbd` without blocking the UI.
void Backend::systemctl(const QString &verb, const QString &fail)
{
    auto *p = new QProcess(this);
    connect(p, &QProcess::finished, this, [=](int code) {
        if (code != 0) {
            QString err = QString::fromUtf8(p->readAllStandardError()).trimmed();
            setMode("");
            emit toast(fail + (err.isEmpty() ? "" : ": " + err.split('\n').last()));
        }
        p->deleteLater();
    });
    p->start("systemctl", {"--user", verb, UNIT});
}

void Backend::startDaemon()
{
    setMode("restarting");
    if (!QStandardPaths::findExecutable("systemctl").isEmpty()
        && QProcess::execute("systemctl", {"--user", "start", UNIT}) == 0)
        return;
    // not installed as a service: run it detached, from next to this executable if it is there
    QString exe = take(neorgb_daemon_path());
    QProcess::startDetached(exe.isEmpty() ? "neorgbd" : exe, {});
}

// Restart neorgbd, and with it the OpenRGB server it spawns.
void Backend::restartDaemon()
{
    setMode("restarting");
    if (unitActive()) {
        systemctl("restart", t("Restart failed"));
    } else if (m_connected) {
        m_quitThenStart = true;
        send("quit");
    } else {
        startDaemon();
    }
}

// Restart neorgbd if it was started before the files installed at that time.
void Backend::restartOutdatedService()
{
    if (unitActive())
        QProcess::execute("systemctl", {"--user", "--no-block", "restart", UNIT});
}

// Switch neorgbd off.  It stays enabled, so it comes back on the next login.
void Backend::stopDaemon()
{
    setMode("off");
    m_quitThenStart = false;
    if (unitActive())
        systemctl("stop", t("Switching off failed"));
    else if (m_connected)
        send("quit");
}

// ----------------------------------------------------------- autostart
// The root helper of the fan service; empty if it is not installed.
QString Backend::fanHelper()
{
    for (const char *dir : {"/usr/libexec/neorgb", "/usr/lib/neorgb"}) {
        QString p = QString(dir) + "/neorgb-cooling-setup";
        if (QFileInfo(p).isExecutable())
            return p;
    }
    return {};
}

void Backend::refreshAutostart()
{
    auto ask = [this](const QStringList &args, bool *value) {
        auto *p = new QProcess(this);
        connect(p, &QProcess::finished, this, [=](int code) {
            *value = code == 0;
            emit autostartChanged();   // also if it did not change: puts a refused switch back
            p->deleteLater();
        });
        connect(p, &QProcess::errorOccurred, p, &QObject::deleteLater);
        p->start("systemctl", args);
    };
    ask({"--user", "is-enabled", "--quiet", UNIT}, &m_autostart);
    ask({"is-enabled", "--quiet", FAN_UNIT}, &m_fanService);
}

void Backend::change(const QString &program, const QStringList &args, const QString &fail)
{
    auto *p = new QProcess(this);
    connect(p, &QProcess::finished, this, [=](int code) {
        if (code == 126)
            ;   // pkexec: the password prompt was cancelled
        else if (code != 0)
            emit toast(fail + ": " + QString::fromUtf8(p->readAllStandardError()).trimmed().split('\n').last());
        refreshAutostart();
        p->deleteLater();
    });
    connect(p, &QProcess::errorOccurred, this, [=](QProcess::ProcessError e) {
        if (e != QProcess::FailedToStart)
            return;
        emit toast(fail + ": " + p->errorString());
        refreshAutostart();
        p->deleteLater();
    });
    p->start(program, args);
}

// Only for the next login; a running service keeps running.
void Backend::setAutostart(bool on)
{
    change("systemctl", {"--user", on ? "enable" : "disable", UNIT}, t("Could not change the autostart"));
}

void Backend::setFanService(bool on)
{
    change("pkexec", {fanHelper(), on ? "enable" : "disable"}, t("Could not change the fan control"));
}

// ----------------------------------------------------------------- tray
Tray::Tray(QObject *parent, Backend *backend, QWindow *win, const QIcon &ico)
    : QObject(parent), b(backend), win(win), updater(neorgb_updater_new())
{
    aBatterySep = menu.addSeparator();   // battery entries go above it
    aBatterySep->setVisible(false);
    aStatus = menu.addAction("");
    aStatus->setEnabled(false);
    menu.addSeparator();
    aShow = menu.addAction("", this, &Tray::showWindow);
    aRestart = menu.addAction("", b, &Backend::restartDaemon);
    aPower = menu.addAction("", this, &Tray::togglePower);
    menu.addSeparator();
    aQuit = menu.addAction("");
    connect(aQuit, &QAction::triggered, qApp, &QCoreApplication::quit);
    icon = new QSystemTrayIcon(ico, this);
    icon->setToolTip("NeoRGB");
    icon->setContextMenu(&menu);
    connect(icon, &QSystemTrayIcon::activated, this, [this](QSystemTrayIcon::ActivationReason r) {
        if (r != QSystemTrayIcon::Trigger)
            return;
        if (this->win->isVisible() && this->win->isActive())
            this->win->hide();
        else
            showWindow();
    });
    connect(b, &Backend::connectedChanged, this, &Tray::refresh);
    connect(b, &Backend::serviceModeChanged, this, &Tray::refresh);
    connect(b, &Backend::languageChanged, this, &Tray::refresh);
    connect(b, &Backend::stateChanged, this, &Tray::refresh);
    refresh();
    icon->show();
}

Tray::~Tray()
{
    neorgb_updater_free(updater);
}

void Tray::refresh()
{
    QByteArray mode = b->serviceMode().toUtf8();
    QString status = b->t(take(neorgb_tray_status(b->connected(), mode.constData())));
    QString power = b->t(take(neorgb_tray_power(b->connected(), mode.constData())));
    aShow->setText(b->t("Open window"));
    aRestart->setText(b->t("Restart service"));
    aQuit->setText(b->t("Quit (service keeps running)"));
    aStatus->setText(status);
    aPower->setText(power);
    this->status = status;
    QByteArray lang = b->language().toUtf8();
    QString lines = take(neorgb_tray_batteries(b->stateJson().constData(), lang.constData()));
    setBatteries(lines.isEmpty() ? QStringList() : lines.split('\n'));
}

// Battery levels: tooltip lines and disabled entries above the status.  The entries are rebuilt only
// when the text changed (the state arrives every second, and an open menu must not flicker).
void Tray::setBatteries(const QStringList &lines)
{
    if (lines != batteries) {
        batteries = lines;
        qDeleteAll(aBatteries);
        aBatteries.clear();
        for (const QString &l : lines) {
            QAction *a = new QAction(l, &menu);
            a->setEnabled(false);
            menu.insertAction(aBatterySep, a);
            aBatteries << a;
        }
        aBatterySep->setVisible(!lines.isEmpty());
    }
    icon->setToolTip("NeoRGB · " + status + (lines.isEmpty() ? "" : "\n" + lines.join('\n')));
}

void Tray::togglePower()
{
    if (neorgb_tray_power_stops(b->connected(), b->serviceMode().toUtf8().constData()))
        b->stopDaemon();
    else
        b->startDaemon();
}

// After an update, replace this process with the new version.
void Tray::restartIfUpdated()
{
    int v = neorgb_updater_check(updater, b->core(), b->connected());
    if (!(v & 1))
        return;
    if (v & 2)
        b->restartOutdatedService();
    icon->hide();
    neorgb_exec_self();   // only returns when that failed: keep running the old version
    neorgb_updater_accept(updater);
    icon->show();
}

void Tray::showWindow()
{
    if (!win->isVisible())   // opened again after it was closed to the tray
        restartIfUpdated();
    win->show();
    win->raise();
    win->requestActivate();
}
