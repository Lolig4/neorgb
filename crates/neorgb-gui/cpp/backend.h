// The objects QML sees: `backend` and its `store`, plus the translator and the tray.
#pragma once
#include "api.h"
#include <QAction>
#include <QMenu>
#include <QObject>
#include <QProcess>
#include <QSettings>
#include <QSystemTrayIcon>
#include <QTimer>
#include <QTranslator>
#include <QVariant>

class QLocalSocket;
class QWindow;

// The daemon state, one property per top-level key.  Rust decides which keys
// changed; only those notify, so open dropdowns and sliders keep their state.
class Store : public QObject {
    Q_OBJECT
    Q_PROPERTY(QVariant devices READ get_devices NOTIFY devicesChanged)
    Q_PROPERTY(QVariant fans READ get_fans NOTIFY fansChanged)
    Q_PROPERTY(QVariant fan_live READ get_fan_live NOTIFY fan_liveChanged)
    Q_PROPERTY(QVariant zones READ get_zones NOTIFY zonesChanged)
    Q_PROPERTY(QVariant sensors READ get_sensors NOTIFY sensorsChanged)
    Q_PROPERTY(QVariant sensor_list READ get_sensor_list NOTIFY sensor_listChanged)
    Q_PROPERTY(QVariant batteries READ get_batteries NOTIFY batteriesChanged)
    Q_PROPERTY(QVariant settings READ get_settings NOTIFY settingsChanged)
    Q_PROPERTY(QVariant models READ get_models NOTIFY modelsChanged)
    Q_PROPERTY(QVariant config READ get_config NOTIFY configChanged)
    Q_PROPERTY(QVariant active_profile READ get_active_profile NOTIFY active_profileChanged)
    Q_PROPERTY(QVariant screen READ get_screen NOTIFY screenChanged)
    Q_PROPERTY(QVariant effects READ get_effects NOTIFY effectsChanged)
    Q_PROPERTY(QVariant effect_order READ get_effect_order NOTIFY effect_orderChanged)
    Q_PROPERTY(QVariant presets READ get_presets NOTIFY presetsChanged)
    Q_PROPERTY(QVariant hw_effects READ get_hw_effects NOTIFY hw_effectsChanged)
    Q_PROPERTY(QVariant uptime READ get_uptime NOTIFY uptimeChanged)
    Q_PROPERTY(QVariant screen_layout READ get_screen_layout NOTIFY screen_layoutChanged)
    Q_PROPERTY(QVariant kb_layouts READ get_kb_layouts NOTIFY kb_layoutsChanged)
    Q_PROPERTY(QVariant razer_module READ get_razer_module NOTIFY razer_moduleChanged)
    Q_PROPERTY(QVariant conflicts READ get_conflicts NOTIFY conflictsChanged)
    Q_PROPERTY(QVariant ha READ get_ha NOTIFY haChanged)
    Q_PROPERTY(QVariant components READ get_components NOTIFY componentsChanged)
public:
    using QObject::QObject;
    void set(const QString &key, const QVariant &value);
    QVariant get_devices() const { return d.value("devices"); }
    QVariant get_fans() const { return d.value("fans"); }
    QVariant get_fan_live() const { return d.value("fan_live"); }
    QVariant get_zones() const { return d.value("zones"); }
    QVariant get_sensors() const { return d.value("sensors"); }
    QVariant get_sensor_list() const { return d.value("sensor_list"); }
    QVariant get_batteries() const { return d.value("batteries"); }
    QVariant get_settings() const { return d.value("settings"); }
    QVariant get_models() const { return d.value("models"); }
    QVariant get_config() const { return d.value("config"); }
    QVariant get_active_profile() const { return d.value("active_profile"); }
    QVariant get_screen() const { return d.value("screen"); }
    QVariant get_effects() const { return d.value("effects"); }
    QVariant get_effect_order() const { return d.value("effect_order"); }
    QVariant get_presets() const { return d.value("presets"); }
    QVariant get_hw_effects() const { return d.value("hw_effects"); }
    QVariant get_uptime() const { return d.value("uptime"); }
    QVariant get_screen_layout() const { return d.value("screen_layout"); }
    QVariant get_kb_layouts() const { return d.value("kb_layouts"); }
    QVariant get_razer_module() const { return d.value("razer_module"); }
    QVariant get_conflicts() const { return d.value("conflicts"); }
    QVariant get_ha() const { return d.value("ha"); }
    QVariant get_components() const { return d.value("components"); }
signals:
    void devicesChanged();
    void fansChanged();
    void fan_liveChanged();
    void zonesChanged();
    void sensorsChanged();
    void sensor_listChanged();
    void batteriesChanged();
    void settingsChanged();
    void modelsChanged();
    void configChanged();
    void active_profileChanged();
    void screenChanged();
    void effectsChanged();
    void effect_orderChanged();
    void presetsChanged();
    void hw_effectsChanged();
    void uptimeChanged();
    void screen_layoutChanged();
    void kb_layoutsChanged();
    void razer_moduleChanged();
    void conflictsChanged();
    void haChanged();
    void componentsChanged();
private:
    QVariantMap d;
};

// Feeds qsTr() (and texts from the daemon) through the Rust table.
class Translator : public QTranslator {
public:
    Translator(NeoCore *core, QObject *parent) : QTranslator(parent), core(core) {}
    QString translate(const char *context, const char *source, const char *disambiguation = nullptr,
                      int n = -1) const override;
    bool isEmpty() const override { return false; }
private:
    NeoCore *core;
};

class Backend : public QObject {
    Q_OBJECT
    Q_PROPERTY(QVariant state READ state NOTIFY stateChanged)
    Q_PROPERTY(QObject *store READ store CONSTANT)
    Q_PROPERTY(QVariant frame READ frame NOTIFY frameChanged)
    Q_PROPERTY(QVariant history READ history NOTIFY historyChanged)
    Q_PROPERTY(bool connected READ connected NOTIFY connectedChanged)
    Q_PROPERTY(QString serviceMode READ serviceMode NOTIFY serviceModeChanged)
    Q_PROPERTY(QString language READ language NOTIFY languageChanged)
    Q_PROPERTY(bool languageChosen READ languageChosen NOTIFY languageChanged)
    Q_PROPERTY(QVariant languages READ languages CONSTANT)
    Q_PROPERTY(QString version READ version CONSTANT)
    Q_PROPERTY(int scrollSpeed READ scrollSpeed WRITE setScrollSpeed NOTIFY scrollSpeedChanged)
    Q_PROPERTY(bool autostart READ autostart NOTIFY autostartChanged)
    Q_PROPERTY(bool fanService READ fanService NOTIFY autostartChanged)
    Q_PROPERTY(bool fanServiceInstalled READ fanServiceInstalled CONSTANT)
public:
    explicit Backend(QObject *parent = nullptr);
    ~Backend() override;
    QVariant state() const { return m_state; }
    QObject *store() const { return m_store; }
    QVariant frame() const { return m_frame; }
    QVariant history() const { return m_history; }
    bool connected() const { return m_connected; }
    QString serviceMode() const { return m_mode; }
    QString language() const;
    bool languageChosen() const;
    QVariant languages() const;
    int scrollSpeed() const { return m_scrollSpeed; }
    void setScrollSpeed(int percent);
    QString version() const;
    bool autostart() const { return m_autostart; }
    bool fanService() const { return m_fanService; }
    bool fanServiceInstalled() const { return !fanHelper().isEmpty(); }
    NeoCore *core() const { return m_core; }
    QString t(const QString &text) const;
    void restartOutdatedService();

    Q_INVOKABLE void call(const QString &method, const QVariant &params);
    Q_INVOKABLE QString paramsText(const QVariant &params) const;   // what call() sends, for the smoke test
    Q_INVOKABLE void setPreview(bool on);
    Q_INVOKABLE void copyText(const QString &text);
    Q_INVOKABLE QVariant keyNames() const;   // Linux key code -> what it types
    Q_INVOKABLE void setLanguage(const QString &lang);
    Q_INVOKABLE void startDaemon();
    Q_INVOKABLE void restartDaemon();
    Q_INVOKABLE void stopDaemon();
    Q_INVOKABLE void refreshAutostart();
    Q_INVOKABLE void setAutostart(bool on);
    Q_INVOKABLE void setFanService(bool on);

signals:
    void stateChanged();
    void frameChanged();
    void historyChanged();
    void connectedChanged();
    void serviceModeChanged();
    void languageChanged();
    void scrollSpeedChanged();
    void autostartChanged();
    void toast(const QString &msg);

private:
    void connectToService();
    void onConnected();
    void onDisconnected();
    void setMode(const QString &mode);
    void send(const char *method, const QVariant &params = {}, const char *tag = "");
    void read();
    void pollState();
    void pollFrame();
    void pollHistory();
    void handleEvent(int kind, const QString &a, const QString &b);
    void systemctl(const QString &verb, const QString &fail);
    static bool unitActive();
    static QString fanHelper();
    void change(const QString &program, const QStringList &args, const QString &fail);
    friend void onEvent(void *, int, const char *, const char *);

    NeoCore *m_core;
    QSettings m_settings;
    int m_scrollSpeed = 100;   // of the mouse wheel, in percent of what other programs scroll
    Translator *m_translator;
    Store *m_store;
    QLocalSocket *m_sock;
    QTimer *m_tState, *m_tFrame, *m_tHist, *m_tRetry;
    QVariant m_state = QVariantMap(), m_frame = QVariantMap();
    QVariantMap m_history;
    bool m_autostart = false, m_fanService = false;
    bool m_connected = false, m_preview = false, m_quitThenStart = false;
    QString m_mode;   // "", "restarting" or "off" (switched off until next login/boot)
};

// Tray icon: left click shows/hides the window, right click opens the menu.
class Tray : public QObject {
    Q_OBJECT
public:
    Tray(QObject *parent, Backend *backend, QWindow *win, const QIcon &icon);
    ~Tray() override;
    void showWindow();
private:
    void refresh();
    void togglePower();
    void restartIfUpdated();
    Backend *b;
    QWindow *win;
    NeoUpdater *updater;
    QMenu menu;
    QAction *aStatus, *aShow, *aRestart, *aPower, *aQuit;
    QSystemTrayIcon *icon;
};
