// Application setup: engine, tray, single instance, screenshots and the smoke test.
#include "backend.h"

#include <QApplication>
#include <QIcon>
#include <QJsonDocument>
#include <QJsonObject>
#include <QLocalServer>
#include <QLocalSocket>
#include <QMouseEvent>
#include <QQmlApplicationEngine>
#include <QQmlContext>
#include <QQmlExpression>
#include <QQuickItem>
#include <QQuickStyle>
#include <QQmlDebuggingEnabler>
#include <QQuickWindow>
#include <functional>
#include <memory>
#include <stdio.h>

static QStringList problems;

static void collect(QtMsgType type, const QMessageLogContext &, const QString &msg)
{
    if (type == QtWarningMsg || type == QtCriticalMsg || type == QtFatalMsg)
        problems << msg;
}

// Ask a running NeoRGB window to come to the front.  True if one answered.
static bool alreadyRunning(const QString &path)
{
    QLocalSocket s;
    s.connectToServer(path);
    if (!s.waitForConnected(300))
        return false;
    s.write("show " + qgetenv("XDG_ACTIVATION_TOKEN") + "\n");
    s.waitForBytesWritten(300);
    s.disconnectFromServer();
    return true;
}

static QString takeString(char *p)
{
    QString s = QString::fromUtf8(p);
    neorgb_free(p);
    return s;
}

// A click anywhere outside a text field finishes it, whatever was clicked.  Most things
// here take no focus, so the field would otherwise go on waiting for Enter.  It finishes
// before the click does its work, so a new name goes to what was being renamed.
class FinishEditing : public QObject {
public:
    using QObject::QObject;
    bool eventFilter(QObject *o, QEvent *e) override
    {
        if (e->type() == QEvent::MouseButtonPress) {
            QQuickItem *field = static_cast<QQuickWindow *>(o)->activeFocusItem();
            QPointF at = static_cast<QMouseEvent *>(e)->scenePosition();
            if (field && field->metaObject()->indexOfProperty("cursorPosition") >= 0
                && !field->contains(field->mapFromScene(at)))
                field->setFocus(false);
        }
        return false;
    }
};

// The first visible text field.
static QQuickItem *textField(QQuickItem *item)
{
    if (!item->isVisible())
        return nullptr;
    if (item->metaObject()->indexOfProperty("cursorPosition") >= 0)
        return item;
    for (QQuickItem *c : item->childItems())
        if (QQuickItem *f = textField(c))
            return f;
    return nullptr;
}

static void click(QQuickWindow *win, QPointF at)
{
    for (QEvent::Type t : {QEvent::MouseButtonPress, QEvent::MouseButtonRelease}) {
        QMouseEvent e(t, at, win->mapToGlobal(at), Qt::LeftButton, t == QEvent::MouseButtonPress ? Qt::LeftButton : Qt::NoButton, Qt::NoModifier);
        QCoreApplication::sendEvent(win, &e);
    }
}

// The first visible button with this text.
static QQuickItem *button(QQuickItem *item, const QString &text)
{
    if (!item->isVisible())
        return nullptr;
    if (item->metaObject()->indexOfSignal("clicked()") >= 0 && (item->property("text").toString() == text || item->property("label").toString() == text))
        return item;
    for (QQuickItem *c : item->childItems())
        if (QQuickItem *b = button(c, text))
            return b;
    return nullptr;
}

// outside extern "C": the generated resource function has C++ linkage
static void initResources()
{
    Q_INIT_RESOURCE(neorgb);   // the linker would drop the resource object otherwise
}

extern "C" int neorgb_run(int argc, char **argv)
{
    initResources();
    bool smoke = false;
    for (int i = 1; i < argc; i++)
        smoke |= QByteArray(argv[i]) == "--smoke-test";
    if (smoke) {   // loads every page without a display or a daemon; never saves a language choice
        if (!qEnvironmentVariableIsSet("QT_QPA_PLATFORM"))
            qputenv("QT_QPA_PLATFORM", "offscreen");
        if (!qEnvironmentVariableIsSet("QT_QUICK_BACKEND"))
            qputenv("QT_QUICK_BACKEND", "software");
        if (!qEnvironmentVariableIsSet("NEORGB_LANG"))
            qputenv("NEORGB_LANG", "en");
        qInstallMessageHandler(collect);
    }
    if (qEnvironmentVariableIsSet("NEORGB_QML_DEBUG"))   // dev helper: for qmlprofiler, with -qmljsdebugger=port:N,block
        QQmlDebuggingEnabler::enableDebugging(true);
    if (!qEnvironmentVariableIsSet("QT_QUICK_CONTROLS_STYLE"))
        qputenv("QT_QUICK_CONTROLS_STYLE", "Basic");
    QQuickStyle::setStyle("Basic");
    QApplication app(argc, argv);
    app.setApplicationName("NeoRGB");
    app.setOrganizationName("neorgb");
    app.setDesktopFileName("neorgb");
    QString shot = qEnvironmentVariable("NEORGB_SCREENSHOT");
    QString guiSocket = takeString(neorgb_gui_socket_path());
    if (!smoke && shot.isEmpty() && alreadyRunning(guiSocket))
        return 0;
    QIcon icon(":/icons/neorgb.svg");
    app.setWindowIcon(icon);

    Backend backend;
    QQmlApplicationEngine engine;
    engine.rootContext()->setContextProperty("backend", &backend);
    backend.setEngine(&engine);
    QObject::connect(&backend, &Backend::languageChanged, &engine, [&engine] { engine.retranslate(); });
    engine.load(QUrl("qrc:/qml/Main.qml"));
    if (engine.rootObjects().isEmpty()) {
        if (smoke) {
            for (const QString &p : problems)
                printf("QML: %s\n", qPrintable(p));
            printf("ERROR: the interface does not load cleanly\n");
        }
        return 1;
    }
    auto *win = qobject_cast<QQuickWindow *>(engine.rootObjects().first());
    win->installEventFilter(new FinishEditing(win));
    std::unique_ptr<Tray> tray;
    QLocalServer server;
    if (shot.isEmpty()) {
        tray = std::make_unique<Tray>(&app, &backend, win, icon);
        if (!smoke) {
            // started after an update: the service may still be the old version
            QObject::connect(&backend, &Backend::stateChanged, &backend, [&backend] {
                if (neorgb_service_outdated(backend.core()))
                    backend.restartOutdatedService();
            }, Qt::SingleShotConnection);
            // closing the window ends the app: the service goes on, with the tray icon
            QLocalServer::removeServer(guiSocket);
            server.setSocketOptions(QLocalServer::UserAccessOption);
            QObject::connect(&server, &QLocalServer::newConnection, [&] {
                // "show TOKEN" from a second start, "toggle TOKEN" and "quit" from the service's tray icon
                QLocalSocket *s = server.nextPendingConnection();
                QObject::connect(s, &QLocalSocket::disconnected, s, &QObject::deleteLater);
                auto read = [s, win, &tray] {
                    if (!s->canReadLine())
                        return;
                    const QList<QByteArray> words = s->readLine().trimmed().split(' ');
                    if (words[0] == "quit" || (words[0] == "toggle" && win->isVisible() && win->isActive()))
                        QCoreApplication::quit();
                    else
                        tray->showWindow(words.value(1));
                };
                QObject::connect(s, &QLocalSocket::readyRead, s, read);
                read();
            });
            server.listen(guiSocket);
        }
    }
    if (!shot.isEmpty()) {   // dev helper: NEORGB_SCREENSHOT=out.png NEORGB_PAGE=1
        win->setProperty("page", qEnvironmentVariableIntValue("NEORGB_PAGE"));
        // NEORGB_SIZE=1600x1400: another window size, to see a whole page or how it wraps
        const QStringList size = qEnvironmentVariable("NEORGB_SIZE").split('x');
        if (size.size() == 2) win->resize(size[0].toInt(), size[1].toInt());
        int delay = qEnvironmentVariableIsSet("NEORGB_DELAY") ? qEnvironmentVariableIntValue("NEORGB_DELAY") : 2500;
        QTimer::singleShot(delay, [&] {
            win->grabWindow().save(shot);
            app.quit();
        });
    }
    if (qEnvironmentVariableIsSet("NEORGB_CALL")) {   // dev helper: NEORGB_CALL='set_global {"spec":{"effect":"static"}}'
        QString spec = qEnvironmentVariable("NEORGB_CALL");
        QString params = spec.section(' ', 1);
        QTimer::singleShot(1500, [&backend, spec, params] {
            backend.call(spec.section(' ', 0, 0), QJsonDocument::fromJson(params.toUtf8()).object().toVariantMap());
        });
    }
    // dev helper: NEORGB_PRESS='Kurve,Neue Kurve,=Leise' presses these buttons, with = types into the first text field
    if (qEnvironmentVariableIsSet("NEORGB_PRESS")) {
        int at = 1500;
        for (const QString &text : qEnvironmentVariable("NEORGB_PRESS").split(',')) {
            QTimer::singleShot(at, [win, text] {
                if (text.startsWith('=')) {
                    if (QQuickItem *f = textField(win->contentItem())) {
                        f->forceActiveFocus();
                        f->setProperty("text", text.mid(1));
                    }
                    return;
                }
                QQuickItem *b = button(win->contentItem(), text);
                for (QQuickItem *p = b; p; p = p->parentItem())   // scroll it into view
                    if (p->metaObject()->indexOfProperty("contentY") >= 0) {
                        double y = b->mapToItem(p, QPointF()).y() + p->property("contentY").toDouble() - p->height() / 2;
                        p->setProperty("contentY", qBound(0.0, y, qMax(0.0, p->property("contentHeight").toDouble() - p->height())));
                        break;
                    }
                QPointF at = b ? b->mapToScene(QPointF(b->width() / 2, b->height() / 2)) : QPointF();
                if (b && QRectF(QPointF(), win->size()).contains(at))
                    click(win, at);
                else
                    fprintf(stderr, "no button '%s'\n", qPrintable(text));
            });
            at += 1500;
        }
    }
    int page = 0;
    std::function<void()> nextPage = [&] {
        if (page < win->property("pageCount").toInt()) {
            win->setProperty("page", page++);
            QTimer::singleShot(300, nextPage);
        } else {   // switch while running: every page re-renders in English
            backend.setLanguage("de");
            QTimer::singleShot(300, &app, &QApplication::quit);
        }
    };
    if (smoke)
        QTimer::singleShot(500, nextPage);

    int rc = app.exec();
    if (!smoke)
        return rc;
    QString german = engine.evaluate(QString::fromUtf8("qsTr(\"Cooling\")")).toString();
    QStringList qml;
    for (const QString &p : problems)
        if (p.contains("qml", Qt::CaseInsensitive) || p.contains("module", Qt::CaseInsensitive))
            qml << p;
    if (german != QString::fromUtf8("Kühlung"))
        qml << "switching the language does not work: '" + german + "'";
    // settings must reach the service the way the pages send them
    win->setProperty("page", 1);
    QQuickItem *field = textField(win->contentItem());
    if (field)
        field->forceActiveFocus();
    bool typing = field && field->hasActiveFocus();
    click(win, QPointF(3, 3));
    if (!typing || field->hasActiveFocus())
        qml << "Ein Klick daneben beendet die Eingabe nicht";
    QQmlExpression sent(engine.rootContext(), nullptr, "backend.paramsText({ fan: 'a', curve: { points: [[1, 2]] } })");
    QString params = sent.evaluate().toString();
    if (params != R"({"curve":{"points":[[1,2]]},"fan":"a"})")
        qml << "Parameter kommen nicht an: '" + params + "'";
    // the button window, which only opens for a mouse: one with a drawing, one without
    problems.clear();
    for (const char *ids : {"046d:c24a", "0000:0000"}) {
        QQmlComponent mouse(&engine);
        mouse.setData(QByteArray(R"(import "qrc:/qml"
            DeviceSettings { device: ({ name: "Test", ids: ")") + ids + R"(", settings: [{ id: "buttons", name: "Buttons", type: "buttons",
                names: [], value: [{ action: "button:1", can: { button: true } }, { action: "key:30", can: { key: true } }] }] }) })", QUrl());
        std::unique_ptr<QObject> made(mouse.create(engine.rootContext()));
        if (!made)
            qml << mouse.errorString();
    }
    qml << problems;
    for (const QString &p : qml)
        printf("QML: %s\n", p.toUtf8().constData());
    if (!qml.isEmpty()) {
        printf("ERROR: the interface does not load cleanly\n");
        return 1;
    }
    printf("OK: all %d pages loaded, switching to German works\n", win->property("pageCount").toInt());
    return rc;
}
