// Application setup: engine, tray, single instance, screenshots and the smoke test.
#include "backend.h"

#include <QApplication>
#include <QIcon>
#include <QJsonDocument>
#include <QJsonObject>
#include <QLocalServer>
#include <QLocalSocket>
#include <QQmlApplicationEngine>
#include <QQmlContext>
#include <QQmlExpression>
#include <QQuickItem>
#include <QQuickStyle>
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
    s.write("show\n");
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

// The first visible button with this text.
static QQuickItem *button(QQuickItem *item, const QString &text)
{
    if (!item->isVisible())
        return nullptr;
    if (item->metaObject()->indexOfSignal("clicked()") >= 0 && item->property("text").toString() == text)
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
            qputenv("NEORGB_LANG", "de");
        qInstallMessageHandler(collect);
    }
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
    QObject::connect(&backend, &Backend::languageChanged, &engine, [&engine] { engine.retranslate(); });
    engine.load(QUrl("qrc:/qml/Main.qml"));
    if (engine.rootObjects().isEmpty()) {
        if (smoke) {
            for (const QString &p : problems)
                printf("QML: %s\n", qPrintable(p));
            printf("FEHLER: Oberfläche lädt nicht sauber\n");
        }
        return 1;
    }
    auto *win = qobject_cast<QQuickWindow *>(engine.rootObjects().first());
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
            // closing the window keeps NeoRGB in the tray; "Beenden" in the tray menu quits
            app.setQuitOnLastWindowClosed(!QSystemTrayIcon::isSystemTrayAvailable());
            QLocalServer::removeServer(guiSocket);
            server.setSocketOptions(QLocalServer::UserAccessOption);
            QObject::connect(&server, &QLocalServer::newConnection, [&] {
                server.nextPendingConnection()->deleteLater();
                tray->showWindow();
            });
            server.listen(guiSocket);
        }
    }
    if (!shot.isEmpty()) {   // dev helper: NEORGB_SCREENSHOT=out.png NEORGB_PAGE=1
        win->setProperty("page", qEnvironmentVariableIntValue("NEORGB_PAGE"));
        int delay = qEnvironmentVariableIsSet("NEORGB_DELAY") ? qEnvironmentVariableIntValue("NEORGB_DELAY") : 2500;
        QTimer::singleShot(delay, [&] {
            win->grabWindow().save(shot);
            app.quit();
        });
    }
    if (qEnvironmentVariableIsSet("NEORGB_HIDE")) {   // dev helper: close to the tray after this many ms, tray or not
        app.setQuitOnLastWindowClosed(false);
        QTimer::singleShot(qEnvironmentVariableIntValue("NEORGB_HIDE"), [win] { win->hide(); });
    }
    if (qEnvironmentVariableIsSet("NEORGB_CALL")) {   // dev helper: NEORGB_CALL='set_global {"spec":{"effect":"static"}}'
        QString spec = qEnvironmentVariable("NEORGB_CALL");
        QString params = spec.section(' ', 1);
        QTimer::singleShot(1500, [&backend, spec, params] {
            backend.call(spec.section(' ', 0, 0), QJsonDocument::fromJson(params.toUtf8()).object().toVariantMap());
        });
    }
    if (qEnvironmentVariableIsSet("NEORGB_PRESS")) {   // dev helper: NEORGB_PRESS='Kurve,Neue Kurve' presses these buttons
        int at = 1500;
        for (const QString &text : qEnvironmentVariable("NEORGB_PRESS").split(',')) {
            QTimer::singleShot(at, [win, text] {
                QQuickItem *b = button(win->contentItem(), text);
                if (!b || !QMetaObject::invokeMethod(b, "clicked"))
                    fprintf(stderr, "no button '%s'\n", qPrintable(text));
            });
            at += 1500;
        }
    }
    int page = 0;
    std::function<void()> nextPage = [&] {
        if (page < 5) {
            win->setProperty("page", page++);
            QTimer::singleShot(300, nextPage);
        } else {   // switch while running: every page re-renders in English
            backend.setLanguage("en");
            QTimer::singleShot(300, &app, &QApplication::quit);
        }
    };
    if (smoke)
        QTimer::singleShot(500, nextPage);

    int rc = app.exec();
    if (!smoke)
        return rc;
    QString english = engine.evaluate(QString::fromUtf8("qsTr(\"Kühlung\")")).toString();
    QStringList qml;
    for (const QString &p : problems)
        if (p.contains("qml", Qt::CaseInsensitive) || p.contains("module", Qt::CaseInsensitive))
            qml << p;
    if (english != "Cooling")
        qml << "Sprachwechsel greift nicht: '" + english + "'";
    // settings must reach the service the way the pages send them
    QQmlExpression sent(engine.rootContext(), nullptr, "backend.paramsText({ fan: 'a', curve: { points: [[1, 2]] } })");
    QString params = sent.evaluate().toString();
    if (params != R"({"curve":{"points":[[1,2]]},"fan":"a"})")
        qml << "Parameter kommen nicht an: '" + params + "'";
    for (const QString &p : qml)
        printf("QML: %s\n", p.toUtf8().constData());
    if (!qml.isEmpty()) {
        printf("FEHLER: Oberfläche lädt nicht sauber\n");
        return 1;
    }
    printf("OK: alle 5 Seiten geladen, Wechsel auf Englisch geht\n");
    return rc;
}
