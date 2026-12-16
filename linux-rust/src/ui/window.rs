use crate::bluetooth::aacp::{
    AACPEvent, BatteryComponent, BatteryInfo, BatteryStatus, ControlCommandIdentifiers,
    HeartRateStatus,
};
use crate::bluetooth::heart_rate_store::{
    self, HeartRatePoint, HeartRateSession, HeartRateStore,
};
use crate::bluetooth::managers::DeviceManagers;
use crate::bluetooth::advanced::Profile;
use crate::devices::enums::{
    AirPodsNoiseControlMode, AirPodsState, DeviceData, DeviceState, DeviceType, NothingAncMode,
    NothingState,
};
use crate::ui::airpods::{
    airpods_view, ear_activity, EarbudAnimation, EarbudVisual, HeartRateExportView,
    HeartRateHistorySelection, HeartRateView, MAX_LIVE_GRAPH_POINTS, Pane,
};
use crate::ui::messages::BluetoothUIMessage;
use crate::ui::nothing::nothing_view;
use crate::utils::{MyTheme, get_app_settings_path, get_devices_path, is_autostart_enabled, set_autostart};
use bluer::{Address};
use iced::border::Radius;
use iced::overlay::menu;
use iced::widget::button::Style;
use iced::widget::rule::FillMode;
use iced::widget::{
    Space, button, column, combo_box, container, svg, row, rule, scrollable, text,
    text_input, toggler
};
use crate::ui::components;
use iced::{Background, Border, Center, Element, Font, Length, Size, Subscription, Task, Theme, daemon, window, Settings, Program};
use log::{debug, error};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::sync::{Mutex, RwLock};

pub fn start_ui(
    ui_rx: UnboundedReceiver<BluetoothUIMessage>,
    start_minimized: bool,
    device_managers: Arc<RwLock<HashMap<String, DeviceManagers>>>,
    // stem_control: Arc<AtomicBool>,
) -> iced::Result {
    let ui_rx = Arc::new(Mutex::new(ui_rx));

    // not sure if this is a good idea
    daemon(
        move || {
            App::new(
                Arc::clone(&ui_rx),
                start_minimized,
                Arc::clone(&device_managers),
                // Arc::clone(&stem_control),
            )
        },
        App::update,
        App::view,
    )
    .subscription(App::subscription)
    .theme(App::theme)
    .title(App::title)
    .settings(Settings {
        // On Wayland this becomes the xdg app_id; it must match the .desktop file
        // basename so COSMIC (and other compositors) can show the right icon/name
        // in the dock and app switcher.
        id: Some(APP_ID.to_string()),
        fonts: vec![include_bytes!("../../assets/font/sf_pro.otf").as_slice().into()],
        default_font: Font::with_name("SF Pro Text"),
        ..Settings::default()
    })
    .run()
}

pub const APP_ID: &str = "me.kavishdevar.librepods";

fn main_window_settings() -> window::Settings {
    let mut settings = window::Settings::default();
    settings.size = Size::new(DEFAULT_WIDTH, 740.0);
    settings.min_size = Some(Size::new(360.0, 420.0));
    // Embed the icon: a relative path is resolved against the current working
    // directory at runtime, which is never the source tree for an installed app.
    settings.icon =
        window::icon::from_file_data(include_bytes!("../../assets/icon.png"), None).ok();
    settings.platform_specific.application_id = APP_ID.to_string();
    settings
}

pub struct App {
    window: Option<window::Id>,
    /// Current window width, for the compact layout.
    window_width: f32,
    selected_tab: Tab,
    theme_state: combo_box::State<MyTheme>,
    selected_theme: MyTheme,
    ui_rx: Arc<Mutex<UnboundedReceiver<BluetoothUIMessage>>>,
    bluetooth_state: BluetoothState,
    paired_devices: HashMap<String, Address>,
    device_states: HashMap<String, DeviceState>,
    /// Per-device earbud active-state fade animations.
    ear_animations: HashMap<String, EarbudAnimation>,
    device_managers: Arc<RwLock<HashMap<String, DeviceManagers>>>,
    pending_add_device: Option<(String, Address)>,
    device_type_state: combo_box::State<DeviceType>,
    selected_device_type: Option<DeviceType>,
    tray_text_mode: bool,
    stem_control: bool,
    prefer_aac: bool,
    low_battery_notifications: bool,
    call_audio: crate::utils::CallAudio,
    vendor_id_enabled: bool,
    vendor_id_available: bool,
    vendor_id_pending: bool,
    vendor_id_error: Option<String>,
    start_on_login: bool,
    /// Whether the "About this device" card is expanded.
    pane: Pane,
    about_expanded: bool,
    /// Last case battery seen per device, shown while the case is out of reach.
    /// Last live case battery per device, saved across restarts.
    saved_cases: HashMap<String, crate::utils::SavedCase>,
    /// Devices a "Connect" request is in progress for, and the last error per device.
    connecting: std::collections::HashSet<String>,
    connect_errors: HashMap<String, String>,
    /// Saved devices (devices.json), cached instead of re-read on every redraw.
    devices: HashMap<String, DeviceData>,
    /// Rename being typed: sent once typing pauses or Enter is pressed.
    pending_rename: Option<(String, String)>,
    rename_generation: u64,
    /// Pairing helper: `None` idle, `Some(None)` searching, `Some(Some(result))` done.
    pairing: Option<Option<Result<String, String>>>,
    /// Desktop dark/light preference from the XDG portal, for the "System" theme.
    system_dark: Option<bool>,
    /// Bluetooth adapter state: `Some(false)` = off or no adapter, `None` = not known yet.
    bluetooth_on: Option<bool>,
    /// Requested Bluetooth power state while the change is in progress.
    bluetooth_pending: Option<bool>,
    bluetooth_error: Option<String>,
    advanced: Option<crate::ui::advanced::AdvancedUi>,
    general_pending: bool,
    general_message: Option<String>,
    hearing_confirm: Option<String>,
    hires_enabled: bool,
    hires_agc: bool,
    hires_reset: bool,
    hires_pause_convo: bool,
    hires_pending: bool,
    hires_error: Option<String>,
    /// Persisted preference: start heart-rate monitoring automatically on connect.
    heart_rate_enabled: bool,
    /// Persistent heart-rate history (SQLite writer thread).
    heart_rate_store: HeartRateStore,
    /// Recent readings for the live graph, per device.
    heart_rate_live: HashMap<String, Vec<HeartRatePoint>>,
    /// Saved sessions shown in the graph picker, newest first.
    heart_rate_sessions: Vec<HeartRateSession>,
    heart_rate_selection: HeartRateHistorySelection,
    /// Downsampled readings for the selected history session.
    heart_rate_history_samples: Vec<HeartRatePoint>,
    /// From/to local-time fields for CSV export.
    heart_rate_export_from: String,
    heart_rate_export_to: String,
    /// Whether the user typed a custom bound; untouched bounds follow the
    /// newest stored sample so new readings are included by default.
    heart_rate_export_from_custom: bool,
    heart_rate_export_to_custom: bool,
    heart_rate_export_pending: bool,
    heart_rate_export_status: Option<Result<String, String>>,
}

pub struct BluetoothState {
    connected_devices: Vec<String>,
}

impl BluetoothState {
    pub fn new() -> Self {
        Self {
            connected_devices: Vec::new(),
        }
    }
}

#[derive(Debug, Clone)]
pub enum Message {
    WindowOpened(window::Id),
    WindowClosed(window::Id),
    WindowResized(f32),
    EarbudAnimationTick,
    SelectPane(Pane),
    SelectTab(Tab),
    ThemeSelected(MyTheme),
    CopyToClipboard(String),
    BluetoothMessage(BluetoothUIMessage),
    // ShowNewDialogTab,
    GotPairedDevices(HashMap<String, Address>),
    StartAddDevice(String, Address),
    SelectDeviceType(DeviceType),
    ConfirmAddDevice,
    CancelAddDevice,
    StateChanged(String, DeviceState),
    /// A single user change to an AirPods setting. Applied to the current state so
    /// a stale snapshot from the last render can't overwrite newer values reported
    /// by the device (upstream issue #423).
    AirPodsChanged(String, AirPodsChange),
    HeartRateSet(String, bool),
    HeartRateApplied(String, bool, Result<(), String>),
    HeartRateHistoryRefresh,
    HeartRateHistorySelected(HeartRateHistorySelection),
    HeartRateExportFromChanged(String),
    HeartRateExportToChanged(String),
    HeartRateExport,
    HeartRateExportFinished(Result<heart_rate_store::HeartRateExport, String>),
    TrayTextModeChanged(bool), // yes, I know I should add all settings to a struct, but I'm lazy
    StemControlChanged(bool),
    PreferAacChanged(bool),
    LowBatteryNotificationsChanged(bool),
    CallAudioChanged(crate::utils::CallAudio),
    VendorIdChanged(bool),
    VendorIdFinished(Result<bool, String>),
    AdvancedLoad(String),
    AdvancedReconnect(String),
    AdvancedLoaded(String, Result<crate::bluetooth::advanced::Snapshot, String>),
    AdvancedEdit(Profile, crate::ui::advanced::Edit),
    AdvancedApply(Profile),
    AdvancedApplied(String, Profile, Result<Vec<u8>, String>),
    AdvancedLoud(bool),
    AdvancedLoudApplied(String, Result<bool, String>),
    GeneralSet(String, ControlCommandIdentifiers, u8),
    GeneralApplied(String, ControlCommandIdentifiers, u8, Result<(), String>),
    HearingPrompt(String),
    HearingCancel,
    HearingSet(String, bool),
    HearingApplied(String, bool, Result<(), String>),
    HiResChanged(bool),
    HiResFinished(bool, Result<(), String>),
    HiResAgcChanged(bool),
    HiResResetChanged(bool),
    HiResPauseConvoChanged(bool),
    HiResTick,
    StartOnLoginChanged(bool),
    ToggleAboutDevice,
    /// Connect a paired device, e.g. AirPods that are currently with an iPhone.
    ConnectDevice(String),
    ConnectFinished(String, Result<(), String>),
    /// AirPods state read off the UI thread when a device connects.
    AirPodsSnapshot(String, Option<AirPodsState>),
    /// Background work finished; nothing to update.
    Ignore,
    /// The name field changed (not sent to the AirPods yet).
    RenameEdited(String, String),
    /// Send the pending rename: `Some(generation)` from the typing pause timer,
    /// `None` on Enter.
    RenameCommit(Option<u64>),
    /// The status shared with the tray and applet (includes data from BLE
    /// broadcasts, such as the case battery, that the AACP connection lacks).
    SharedStatus(crate::ipc::Status),
    StartPairing,
    SystemDarkChanged(bool),
    BluetoothPowered(bool),
    BluetoothToggle(bool),
    BluetoothToggleFinished(Result<bool, String>),
    PairingFinished(Result<String, String>),
}

#[derive(Clone, Debug)]
pub enum AirPodsChange {
    DeviceName(String),
    NoiseControlMode(AirPodsNoiseControlMode),
    ConversationAwareness(bool),
    PersonalizedVolume(bool),
    AllowOffMode(bool),
}

fn noise_control_modes(allow_off: bool) -> combo_box::State<AirPodsNoiseControlMode> {
    let mut modes = vec![
        AirPodsNoiseControlMode::Transparency,
        AirPodsNoiseControlMode::NoiseCancellation,
        AirPodsNoiseControlMode::Adaptive,
    ];
    if allow_off {
        modes.insert(0, AirPodsNoiseControlMode::Off);
    }
    combo_box::State::new(modes)
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Tab {
    Device(String),
    Settings,
    Pair,
    AddDevice,
}

/// Sidebar width, and the icon-only width used in narrow windows.
const SIDEBAR_WIDTH: f32 = 220.0;
const DEFAULT_WIDTH: f32 = 980.0;
const SIDEBAR_COMPACT: f32 = 64.0;
/// Below this window width, the sidebar shows icons only and cards stack.
const COMPACT_BELOW: f32 = 810.0;

impl App {
    pub fn new(
        ui_rx: Arc<Mutex<UnboundedReceiver<BluetoothUIMessage>>>,
        start_minimized: bool,
        device_managers: Arc<RwLock<HashMap<String, DeviceManagers>>>,
        // stem_control: Arc<AtomicBool>,
    ) -> (Self, Task<Message>) {


        let wait_task = Task::perform(wait_for_message(Arc::clone(&ui_rx)), |msg| msg);

        let (window, open_task) = if start_minimized {
            (None, Task::none())
        } else {
            let settings = main_window_settings();
            let (id, open) = window::open(settings);
            (Some(id), open.map(Message::WindowOpened))
        };

        let app_settings_path = get_app_settings_path();
        let settings = std::fs::read_to_string(&app_settings_path)
            .ok()
            .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok());
        let selected_theme = settings
            .clone()
            .and_then(|v| v.get("theme").cloned())
            .and_then(|t| serde_json::from_value(t).ok())
            .unwrap_or(MyTheme::System);
        let tray_text_mode = settings
            .clone()
            .and_then(|v| v.get("tray_text_mode").cloned())
            .and_then(|ttm| serde_json::from_value(ttm).ok())
            .unwrap_or(false);
        let stem_control = settings
            .clone()
            .and_then(|v| v.get("stem_control").cloned())
            .and_then(|s| serde_json::from_value(s).ok())
            .unwrap_or(false);
        let prefer_aac = crate::utils::load_prefer_aac();
        let low_battery_notifications = settings
            .clone()
            .and_then(|v| v.get("low_battery_notifications").cloned())
            .and_then(|s| serde_json::from_value(s).ok())
            .unwrap_or(true);
        let vendor_status = crate::vendor_id::status();

        let bluetooth_state = BluetoothState::new();

        // let dummy_device_state = DeviceState::AirPods(AirPodsState {
        //     conversation_awareness_enabled: false,
        // });
        // let device_states = HashMap::from([
        //     ("28:2D:7F:C2:05:5B".to_string(), dummy_device_state),
        // ]);

        let device_states = HashMap::new();
        let heart_rate_sessions =
            heart_rate_store::load_sessions(heart_rate_store::MAX_SESSIONS);
        let (heart_rate_export_from, heart_rate_export_to) =
            heart_rate_store::time_bounds()
                .map(|(start, end)| {
                    (
                        crate::utils::format_local_datetime_input(start),
                        crate::utils::format_local_datetime_input(end),
                    )
                })
                .unwrap_or_default();
        (
            Self {
                window,
                window_width: DEFAULT_WIDTH,
                selected_tab: Tab::Device("none".to_string()),
                theme_state: combo_box::State::new(vec![
                    MyTheme::System,
                    MyTheme::Light,
                    MyTheme::Dark,
                    MyTheme::Dracula,
                    MyTheme::Nord,
                    MyTheme::SolarizedLight,
                    MyTheme::SolarizedDark,
                    MyTheme::GruvboxLight,
                    MyTheme::GruvboxDark,
                    MyTheme::CatppuccinLatte,
                    MyTheme::CatppuccinFrappe,
                    MyTheme::CatppuccinMacchiato,
                    MyTheme::CatppuccinMocha,
                    MyTheme::TokyoNight,
                    MyTheme::TokyoNightStorm,
                    MyTheme::TokyoNightLight,
                    MyTheme::KanagawaWave,
                    MyTheme::KanagawaDragon,
                    MyTheme::KanagawaLotus,
                    MyTheme::Moonfly,
                    MyTheme::Nightfly,
                    MyTheme::Oxocarbon,
                    MyTheme::Ferra,
                ]),
                selected_theme,
                ui_rx,
                bluetooth_state,
                paired_devices: HashMap::new(),
                device_states,
                ear_animations: HashMap::new(),
                pending_add_device: None,
                device_type_state: combo_box::State::new(vec![DeviceType::Nothing]),
                selected_device_type: None,
                device_managers,
                tray_text_mode,
                stem_control,
                prefer_aac,
                low_battery_notifications,
                call_audio: crate::utils::load_call_audio(),
                vendor_id_enabled: vendor_status.as_ref().copied().unwrap_or(false),
                vendor_id_available: vendor_status.is_ok(),
                vendor_id_pending: false,
                vendor_id_error: vendor_status.err(),
                start_on_login: is_autostart_enabled(),
                pane: Pane::Audio,
                about_expanded: false,
                saved_cases: crate::utils::load_last_cases(),
                connecting: Default::default(),
                connect_errors: HashMap::new(),
                devices: crate::utils::load_devices(),
                pending_rename: None,
                rename_generation: 0,
                pairing: None,
                system_dark: crate::ui::system_theme::read(),
                advanced: None,
                general_pending: false,
                general_message: None,
                hearing_confirm: None,
                hires_enabled: crate::utils::load_hires_setting("hires_mic_enabled", false),
                hires_agc: crate::utils::load_hires_setting("hires_mic_agc", true),
                hires_reset: crate::utils::load_hires_setting("hires_mic_a2dp_reset", true),
                hires_pause_convo: crate::utils::load_hires_setting("hires_mic_pause_convo", false),
                hires_pending: false,
                hires_error: None,
                bluetooth_on: None,
                bluetooth_pending: None,
                bluetooth_error: None,
                heart_rate_enabled: crate::utils::load_heart_rate_enabled(),
                heart_rate_store: HeartRateStore::open(),
                heart_rate_live: HashMap::new(),
                heart_rate_sessions,
                heart_rate_selection: HeartRateHistorySelection::Live,
                heart_rate_history_samples: Vec::new(),
                heart_rate_export_from,
                heart_rate_export_to,
                heart_rate_export_from_custom: false,
                heart_rate_export_to_custom: false,
                heart_rate_export_pending: false,
                heart_rate_export_status: None,
            },
            Task::batch(vec![open_task, wait_task]),
        )
    }

    fn title(&self, _id: window::Id) -> String {
        "LibrePods".to_string()
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::WindowOpened(id) => {
                self.window = Some(id);
                Task::none()
            }
            Message::WindowClosed(id) => {
                if self.window == Some(id) {
                    self.window = None;
                }
                Task::none()
            }
            Message::WindowResized(width) => {
                self.window_width = width;
                Task::none()
            }
            Message::EarbudAnimationTick => Task::none(),
            Message::SelectTab(tab) => {
                self.selected_tab = tab;
                self.pane = Pane::Audio;
                iced::widget::operation::snap_to("page", scrollable::RelativeOffset::START)
            }
            Message::SelectPane(pane) => {
                self.pane = pane;
                let scroll = iced::widget::operation::snap_to("page", scrollable::RelativeOffset::START);
                if pane == Pane::Hearing && self.advanced.is_none()
                    && let Tab::Device(mac) = &self.selected_tab
                {
                    return Task::batch([scroll, self.update(Message::AdvancedLoad(mac.clone()))]);
                }
                scroll
            }
            Message::ThemeSelected(theme) => {
                self.selected_theme = theme;
                self.save_settings();
                Task::none()
            }
            Message::CopyToClipboard(data) => iced::clipboard::write(data),
            Message::BluetoothMessage(ui_message) => {
                match ui_message {
                    BluetoothUIMessage::NoOp => {
                        let ui_rx = Arc::clone(&self.ui_rx);

                        Task::perform(wait_for_message(ui_rx), |msg| msg)
                    }
                    BluetoothUIMessage::OpenWindow => {
                        let ui_rx = Arc::clone(&self.ui_rx);
                        let wait_task = Task::perform(wait_for_message(ui_rx), |msg| msg);
                        debug!("Opening main window...");
                        if let Some(window_id) = self.window {
                            Task::batch(vec![window::gain_focus(window_id), wait_task])
                        } else {
                            let settings = main_window_settings();
                            let (new_window_task, open_task) = window::open(settings);
                            self.window = Some(new_window_task);
                            Task::batch(vec![open_task.map(Message::WindowOpened), wait_task])
                        }
                    }
                    BluetoothUIMessage::DeviceConnected(mac) => {
                        let ui_rx = Arc::clone(&self.ui_rx);
                        let wait_task = Task::perform(wait_for_message(ui_rx), |msg| msg);
                        self.connecting.remove(&mac);
                        self.connect_errors.remove(&mac);
                        debug!(
                            "Device connected: {}. Adding to connected devices list",
                            mac
                        );
                        let mut already_connected = false;
                        for device in &self.bluetooth_state.connected_devices {
                            if device == &mac {
                                already_connected = true;
                                break;
                            }
                        }
                        if !already_connected {
                            self.bluetooth_state.connected_devices.push(mac.clone());
                        }

                        // self.device_states.insert(mac.clone(), DeviceState::AirPods(AirPodsState {
                        //     conversation_awareness_enabled: false,
                        // }));

                        // A newly paired device is saved when it first connects.
                        if !self.devices.contains_key(&mac) {
                            self.devices = crate::utils::load_devices();
                        }
                        let type_ = self.devices.get(&mac).map(|d| d.type_.clone());
                        match type_ {
                            Some(DeviceType::AirPods) => {
                                let name = self.devices.get(&mac).map(|d| d.name.clone())
                                    .unwrap_or_else(|| "AirPods".to_string());
                                let managers = Arc::clone(&self.device_managers);
                                let mac_for_msg = mac.clone();
                                return Task::batch(vec![
                                    wait_task,
                                    Task::perform(
                                        airpods_snapshot(managers, mac.clone(), name),
                                        move |state| Message::AirPodsSnapshot(mac_for_msg.clone(), state),
                                    ),
                                ]);
                            }
                            Some(DeviceType::Nothing) => {
                                self.device_states.insert(
                                    mac.clone(),
                                    DeviceState::Nothing(NothingState {
                                        anc_mode: NothingAncMode::Off,
                                        anc_mode_state: combo_box::State::new(vec![
                                            NothingAncMode::Off,
                                            NothingAncMode::Transparency,
                                            NothingAncMode::AdaptiveNoiseCancellation,
                                            NothingAncMode::LowNoiseCancellation,
                                            NothingAncMode::MidNoiseCancellation,
                                            NothingAncMode::HighNoiseCancellation,
                                        ]),
                                    }),
                                );
                            }
                            _ => {}
                        }

                        Task::batch(vec![wait_task])
                    }
                    BluetoothUIMessage::DeviceDisconnected(mac) => {
                        let ui_rx = Arc::clone(&self.ui_rx);
                        let wait_task = Task::perform(wait_for_message(ui_rx), |msg| msg);
                        debug!("Device disconnected: {}", mac);

                        self.bluetooth_state
                            .connected_devices
                            .retain(|device| device != &mac);

                        let was_monitoring = matches!(
                            self.device_states.get(&mac),
                            Some(DeviceState::AirPods(state))
                                if state.heart_rate != HeartRateStatus::Inactive
                        );
                        self.heart_rate_live.remove(&mac);
                        if was_monitoring {
                            self.heart_rate_store.end_session();
                            self.refresh_heart_rate_history();
                        }
                        self.device_states.remove(&mac);
                        self.ear_animations.remove(&mac);
                        // A user-requested reconnect owns the old channel and will
                        // deliver the new settings to this same editor.
                        if !self.advanced.as_ref().is_some_and(|s| s.mac == mac && s.reconnecting) {
                            if self.advanced.as_ref().is_some_and(|s| s.mac == mac) {
                                self.advanced = None;
                            }
                            crate::utils::spawn_bg(async move { crate::bluetooth::advanced::forget(&mac).await; });
                        }


                        Task::batch(vec![wait_task])
                    }
                    BluetoothUIMessage::AACPUIEvent(mac, event) => {
                        let ui_rx = Arc::clone(&self.ui_rx);
                        let wait_task = Task::perform(wait_for_message(ui_rx), |msg| msg);
                        // First connection of new AirPods: they're saved to devices.json
                        // shortly after connecting, so pick them up on their first event.
                        if !self.device_states.contains_key(&mac)
                            && self.bluetooth_state.connected_devices.contains(&mac)
                        {
                            self.devices = crate::utils::load_devices();
                            if let Some(d) = self.devices.get(&mac)
                                && d.type_ == DeviceType::AirPods
                            {
                                let managers = Arc::clone(&self.device_managers);
                                let (name, m) = (d.name.clone(), mac.clone());
                                return Task::batch(vec![
                                    wait_task,
                                    Task::perform(airpods_snapshot(managers, mac.clone(), name), move |st| {
                                        Message::AirPodsSnapshot(m.clone(), st)
                                    }),
                                ]);
                            }
                        }
                        debug!("AACP UI Event for {}: {:?}", mac, event);
                        match event {
                            AACPEvent::ControlCommand(status) => {
                                if let Some(DeviceState::AirPods(state)) = self.device_states.get_mut(&mac) {
                                    state.control_values.insert(status.identifier, status.value.clone());
                                }
                                match status.identifier {
                                ControlCommandIdentifiers::ListeningMode => {
                                    let mode = status
                                        .value
                                        .first()
                                        .map(AirPodsNoiseControlMode::from_byte)
                                        .unwrap_or(AirPodsNoiseControlMode::Transparency);
                                    if let Some(DeviceState::AirPods(state)) =
                                        self.device_states.get_mut(&mac)
                                    {
                                        state.noise_control_mode = mode;
                                    }
                                }
                                ControlCommandIdentifiers::ConversationDetectConfig => {
                                    let is_enabled = match status.value.as_slice() {
                                        [0x01] => true,
                                        [0x02] => false,
                                        _ => {
                                            error!(
                                                "Unknown Conversation Detect Config value: {:?}",
                                                status.value
                                            );
                                            false
                                        }
                                    };
                                    if let Some(DeviceState::AirPods(state)) =
                                        self.device_states.get_mut(&mac)
                                    {
                                        state.conversation_awareness_enabled = is_enabled;
                                    }
                                }
                                ControlCommandIdentifiers::AdaptiveVolumeConfig => {
                                    let is_enabled = match status.value.as_slice() {
                                        [0x01] => true,
                                        [0x02] => false,
                                        _ => {
                                            error!(
                                                "Unknown Adaptive Volume Config value: {:?}",
                                                status.value
                                            );
                                            false
                                        }
                                    };
                                    if let Some(DeviceState::AirPods(state)) =
                                        self.device_states.get_mut(&mac)
                                    {
                                        state.personalized_volume_enabled = is_enabled;
                                    }
                                }
                                ControlCommandIdentifiers::AllowOffOption => {
                                    let is_enabled = match status.value.as_slice() {
                                        [0x01] => true,
                                        [0x02] => false,
                                        _ => {
                                            error!(
                                                "Unknown Allow Off Option value: {:?}",
                                                status.value
                                            );
                                            false
                                        }
                                    };
                                    if let Some(DeviceState::AirPods(state)) =
                                        self.device_states.get_mut(&mac)
                                    {
                                        state.allow_off_mode = is_enabled;
                                        state.noise_control_state = combo_box::State::new({
                                            let mut modes = vec![
                                                AirPodsNoiseControlMode::Transparency,
                                                AirPodsNoiseControlMode::NoiseCancellation,
                                                AirPodsNoiseControlMode::Adaptive,
                                            ];
                                            if is_enabled {
                                                modes.insert(0, AirPodsNoiseControlMode::Off);
                                            }
                                            modes
                                        });
                                    }
                                }
                                _ => {
                                    debug!("Unhandled Control Command Status: {:?}", status);
                                }
                                }
                            },
                            AACPEvent::BatteryInfo(battery_info) => {
                                if let Some(case) = battery_info.iter().find(|b| b.component == BatteryComponent::Case) {
                                    self.remember_case(&mac, case);
                                }
                                if let Some(DeviceState::AirPods(state)) =
                                    self.device_states.get_mut(&mac)
                                {
                                    state.battery = battery_info;
                                    debug!("Updated battery info for {}: {:?}", mac, state.battery);
                                }
                            }
                            AACPEvent::EarDetection(_, new_status) => {
                                if let Some(DeviceState::AirPods(state)) =
                                    self.device_states.get_mut(&mac)
                                {
                                    state.ear_status = new_status;
                                }
                                self.sync_ear_activity(&mac, true);
                            }
                            AACPEvent::BudRole(side) => {
                                if let Some(DeviceState::AirPods(state)) =
                                    self.device_states.get_mut(&mac)
                                {
                                    state.primary_bud = Some(side);
                                }
                                self.sync_ear_activity(&mac, true);
                            }
                            AACPEvent::HeartRate(status) => {
                                if let Some(DeviceState::AirPods(state)) =
                                    self.device_states.get_mut(&mac)
                                {
                                    state.heart_rate = status;
                                }
                                if status == HeartRateStatus::Inactive {
                                    self.heart_rate_store.end_session();
                                    self.heart_rate_live.remove(&mac);
                                    self.refresh_heart_rate_history();
                                }
                            }
                            AACPEvent::HeartRateReading(sample) => {
                                let ts_ms = heart_rate_store::now_ms();
                                self.heart_rate_store.record(&mac, ts_ms, sample);
                                let live = self.heart_rate_live.entry(mac.clone()).or_default();
                                let started_new_session = live.is_empty();
                                live.push(HeartRatePoint {
                                    ts_ms,
                                    bpm: sample.bpm,
                                });
                                if live.len() > MAX_LIVE_GRAPH_POINTS {
                                    let excess = live.len() - MAX_LIVE_GRAPH_POINTS;
                                    live.drain(..excess);
                                }
                                if started_new_session {
                                    self.refresh_heart_rate_history();
                                }
                            }
                            _ => {}
                        }
                        Task::batch(vec![wait_task])
                    }
                    BluetoothUIMessage::ATTNotification(mac, handle, value) => {
                        debug!(
                            "ATT Notification for {}: handle=0x{:04X}, value={:?}",
                            mac, handle, value
                        );

                        // TODO: Handle Nothing's ANC Mode changes here

                        let ui_rx = Arc::clone(&self.ui_rx);
                        let wait_task = Task::perform(wait_for_message(ui_rx), |msg| msg);
                        Task::batch(vec![wait_task])
                    }
                }
            }
            // Message::ShowNewDialogTab => {
            //     debug!("switching to Add Device tab");
            //     self.selected_tab = Tab::AddDevice;
            //     Task::perform(load_paired_devices(), Message::GotPairedDevices)
            // }
            Message::GotPairedDevices(map) => {
                self.paired_devices = map;
                Task::none()
            }
            Message::StartAddDevice(name, addr) => {
                self.pending_add_device = Some((name, addr));
                self.selected_device_type = None;
                Task::none()
            }
            Message::SelectDeviceType(device_type) => {
                self.selected_device_type = Some(device_type);
                Task::none()
            }
            Message::ConfirmAddDevice => {
                if let Some((name, addr)) = self.pending_add_device.take()
                    && let Some(type_) = self.selected_device_type.take()
                {
                    let devices_path = get_devices_path();
                    let devices_json = std::fs::read_to_string(&devices_path).unwrap_or_else(|e| {
                        if e.kind() != std::io::ErrorKind::NotFound { error!("Failed to read devices file: {}", e); }
                        "{}".to_string()
                    });
                    let mut devices_list: HashMap<String, DeviceData> =
                        serde_json::from_str(&devices_json).unwrap_or_else(|e| {
                            error!("Deserialization failed: {}", e);
                            HashMap::new()
                        });
                    devices_list.insert(
                        addr.to_string(),
                        DeviceData {
                            name,
                            type_: type_.clone(),
                            information: None,
                        },
                    );
                    let updated_json = serde_json::to_string(&devices_list).unwrap_or_else(|e| {
                        error!("Serialization failed: {}", e);
                        "{}".to_string()
                    });
                    if let Err(e) = std::fs::write(&devices_path, updated_json) {
                        error!("Failed to write devices file: {}", e);
                    }
                    self.devices = crate::utils::load_devices();
                    self.selected_tab = Tab::Device(addr.to_string());
                }
                Task::none()
            }
            Message::CancelAddDevice => {
                self.pending_add_device = None;
                self.selected_device_type = None;
                Task::none()
            }
            Message::ConnectDevice(mac) => {
                let Ok(addr) = mac.parse::<Address>() else {
                    return Task::none();
                };
                self.connect_errors.remove(&mac);
                self.connecting.insert(mac.clone());
                Task::perform(
                    async move { crate::bluetooth::discovery::connect_device(addr).await },
                    move |result| Message::ConnectFinished(mac.clone(), result),
                )
            }
            Message::Ignore => Task::none(),
            Message::BluetoothPowered(on) => {
                self.bluetooth_on = Some(on);
                Task::none()
            }
            Message::BluetoothToggle(on) => {
                if self.bluetooth_pending.is_some() || self.bluetooth_on.is_none() {
                    return Task::none();
                }
                self.bluetooth_pending = Some(on);
                self.bluetooth_error = None;
                Task::perform(
                    async move {
                        crate::bluetooth::discovery::set_bluetooth_powered(on).await?;
                        Ok(on)
                    },
                    Message::BluetoothToggleFinished,
                )
            }
            Message::BluetoothToggleFinished(result) => {
                self.bluetooth_pending = None;
                match result {
                    Ok(on) => {
                        self.bluetooth_on = Some(on);
                        self.bluetooth_error = None;
                    }
                    Err(error) => self.bluetooth_error = Some(error),
                }
                Task::none()
            }
            Message::SystemDarkChanged(dark) => {
                debug!("Desktop color scheme changed: {}", if dark { "dark" } else { "light" });
                self.system_dark = Some(dark);
                Task::none()
            }
            Message::StartPairing => {
                self.pairing = Some(None);
                Task::perform(crate::bluetooth::discovery::pair_new_airpods(), Message::PairingFinished)
            }
            Message::PairingFinished(result) => {
                self.pairing = Some(Some(result));
                Task::none()
            }
            Message::SharedStatus(status) => {
                let mac = self.bluetooth_state.connected_devices.iter().find(|m| {
                    self.devices.get(*m).is_some_and(|d| d.type_ == DeviceType::AirPods)
                }).cloned();
                if let (Some(mac), Some(case)) = (mac, status.case) {
                    let info = BatteryInfo {
                        component: BatteryComponent::Case,
                        level: case.level,
                        status: if !case.connected {
                            BatteryStatus::Disconnected
                        } else if case.charging {
                            BatteryStatus::Charging
                        } else {
                            BatteryStatus::NotCharging
                        },
                    };
                    self.remember_case(&mac, &info);
                    // Only fill in a live case reading the AirPods didn't give us directly.
                    if case.connected
                        && let Some(DeviceState::AirPods(state)) = self.device_states.get_mut(&mac)
                        && !state.battery.iter().any(|b| b.component == BatteryComponent::Case)
                    {
                        state.battery.push(info);
                    }
                }
                Task::none()
            }
            Message::RenameEdited(mac, name) => {
                if let Some(DeviceState::AirPods(state)) = self.device_states.get_mut(&mac) {
                    state.device_name = name.clone();
                }
                self.pending_rename = Some((mac, name));
                self.rename_generation += 1;
                let generation = self.rename_generation;
                Task::perform(
                    async { tokio::time::sleep(std::time::Duration::from_millis(800)).await },
                    move |_| Message::RenameCommit(Some(generation)),
                )
            }
            Message::RenameCommit(generation) => {
                if generation.is_some_and(|g| g != self.rename_generation) {
                    return Task::none(); // more typing happened since
                }
                match self.pending_rename.take() {
                    Some((mac, name)) if !name.trim().is_empty() => self.update(
                        Message::AirPodsChanged(mac, AirPodsChange::DeviceName(name.trim().to_string())),
                    ),
                    _ => Task::none(),
                }
            }
            Message::AirPodsSnapshot(mac, state) => {
                match state {
                    Some(state) if self.bluetooth_state.connected_devices.contains(&mac) => {
                        if let Some(case) = state.battery.iter().find(|b| b.component == BatteryComponent::Case) {
                            self.remember_case(&mac, &case);
                        }
                        self.device_states
                            .insert(mac.clone(), DeviceState::AirPods(state));
                        self.sync_ear_activity(&mac, false);
                    }
                    Some(_) => debug!("Ignoring snapshot for {}: no longer connected", mac),
                    None => error!("AirPods {} connected but no AACP manager was found", mac),
                }
                Task::none()
            }
            Message::ConnectFinished(mac, result) => {
                self.connecting.remove(&mac);
                if let Err(e) = result {
                    self.connect_errors.insert(mac, e);
                }
                Task::none()
            }
            Message::ToggleAboutDevice => {
                self.about_expanded = !self.about_expanded;
                Task::none()
            }
            Message::AirPodsChanged(mac, change) => {
                // Send the change to the AirPods here, not in the view: buttons build
                // their message while rendering, so the view must stay side-effect free.
                {
                    let managers = Arc::clone(&self.device_managers);
                    let (mac, change) = (mac.clone(), change.clone());
                    crate::utils::spawn_bg(async move {
                        let aacp = managers.read().await.get(&mac).and_then(|m| m.get_aacp());
                        match aacp {
                            Some(aacp) => crate::ui::airpods::send_change(aacp, &change),
                            None => error!("No AACP manager for {}; change not sent", mac),
                        }
                    });
                }
                if let AirPodsChange::DeviceName(name) = &change {
                    save_device_name(&mac, name);
                    if let Some(d) = self.devices.get_mut(&mac) {
                        d.name = name.clone();
                    }
                    crate::ipc::set_device_name(name.clone());
                }
                if let Some(DeviceState::AirPods(state)) = self.device_states.get_mut(&mac) {
                    match change {
                        AirPodsChange::DeviceName(name) => state.device_name = name,
                        AirPodsChange::NoiseControlMode(mode) => state.noise_control_mode = mode,
                        AirPodsChange::ConversationAwareness(v) => {
                            state.conversation_awareness_enabled = v
                        }
                        AirPodsChange::PersonalizedVolume(v) => state.personalized_volume_enabled = v,
                        AirPodsChange::AllowOffMode(v) => {
                            state.allow_off_mode = v;
                            state.noise_control_state = noise_control_modes(v);
                        }
                    }
                }
                Task::none()
            }
            Message::HeartRateSet(mac, enabled) => {
                self.heart_rate_enabled = enabled;
                self.save_settings();
                let managers = Arc::clone(&self.device_managers);
                let task_mac = mac.clone();
                Task::perform(
                    async move {
                        let aacp = {
                            let managers = managers.read().await;
                            managers
                                .get(&task_mac)
                                .and_then(|m| m.get_aacp())
                                .ok_or_else(|| "AirPods are not connected.".to_string())?
                        };
                        let result = if enabled {
                            aacp.start_heart_rate().await
                        } else {
                            aacp.stop_heart_rate().await
                        };
                        result.map_err(|e| format!("Could not update heart rate monitoring: {e}"))
                    },
                    move |result| Message::HeartRateApplied(mac.clone(), enabled, result),
                )
            }
            Message::HeartRateApplied(mac, enabled, result) => {
                if let Err(error) = result {
                    error!("Heart rate change failed for {} ({}): {}", mac, if enabled { "start" } else { "stop" }, error);
                    if enabled {
                        // The manual enable failed, so don't keep retrying it on reconnect.
                        if self.heart_rate_enabled {
                            self.heart_rate_enabled = false;
                            self.save_settings();
                        }
                        if let Some(DeviceState::AirPods(state)) = self.device_states.get_mut(&mac)
                            && state.heart_rate == HeartRateStatus::Waiting
                        {
                            state.heart_rate = HeartRateStatus::Inactive;
                        }
                    }
                }
                if !enabled {
                    self.heart_rate_store.end_session();
                    self.refresh_heart_rate_history();
                }
                Task::none()
            }
            Message::HeartRateHistoryRefresh => {
                self.refresh_heart_rate_history();
                self.refresh_heart_rate_export_bounds();
                Task::none()
            }
            Message::HeartRateHistorySelected(selection) => {
                match selection {
                    HeartRateHistorySelection::Live => {
                        self.heart_rate_selection = HeartRateHistorySelection::Live;
                        self.heart_rate_history_samples.clear();
                    }
                    HeartRateHistorySelection::Session(id) => {
                        if self.heart_rate_sessions.iter().any(|session| session.id == id) {
                            let samples = heart_rate_store::load_session_samples(id);
                            self.heart_rate_history_samples = heart_rate_store::downsample(&samples, 600);
                            self.heart_rate_selection = HeartRateHistorySelection::Session(id);
                        }
                    }
                }
                Task::none()
            }
            Message::HeartRateExportFromChanged(value) => {
                self.heart_rate_export_from = value;
                self.heart_rate_export_from_custom = true;
                self.heart_rate_export_status = None;
                Task::none()
            }
            Message::HeartRateExportToChanged(value) => {
                self.heart_rate_export_to = value;
                self.heart_rate_export_to_custom = true;
                self.heart_rate_export_status = None;
                Task::none()
            }
            Message::HeartRateExport => {
                if self.heart_rate_export_pending {
                    return Task::none();
                }
                self.refresh_heart_rate_export_bounds();
                let from = match parse_heart_rate_export_bound(
                    &self.heart_rate_export_from,
                    false,
                    "From",
                ) {
                    Ok(bound) => bound,
                    Err(error) => {
                        self.heart_rate_export_status = Some(Err(error));
                        return Task::none();
                    }
                };
                let to = match parse_heart_rate_export_bound(
                    &self.heart_rate_export_to,
                    true,
                    "To",
                ) {
                    Ok(bound) => bound,
                    Err(error) => {
                        self.heart_rate_export_status = Some(Err(error));
                        return Task::none();
                    }
                };
                if let (Some(from), Some(to)) = (from, to)
                    && from > to
                {
                    self.heart_rate_export_status = Some(Err(
                        "From time must be before or equal to To time.".to_string(),
                    ));
                    return Task::none();
                }
                self.heart_rate_export_pending = true;
                self.heart_rate_export_status = None;
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || heart_rate_store::export_csv(from, to))
                            .await
                            .map_err(|e| format!("CSV export failed: {e}"))?
                    },
                    Message::HeartRateExportFinished,
                )
            }
            Message::HeartRateExportFinished(result) => {
                self.heart_rate_export_pending = false;
                self.heart_rate_export_status = Some(result.map(|export| {
                    format!(
                        "Exported {} readings to {}",
                        export.rows,
                        export.path.display()
                    )
                }));
                Task::none()
            }
            Message::StateChanged(mac, state) => {
                let is_airpods = matches!(state, DeviceState::AirPods(_));
                self.device_states.insert(mac.clone(), state);
                // if airpods, update the noise control state combo box based on allow off mode
                let type_ = self.devices.get(&mac).map(|d| d.type_.clone());
                if let Some(DeviceType::AirPods) = type_
                    && let Some(DeviceState::AirPods(state)) = self.device_states.get_mut(&mac)
                {
                    state.noise_control_state = combo_box::State::new({
                        let mut modes = vec![
                            AirPodsNoiseControlMode::Transparency,
                            AirPodsNoiseControlMode::NoiseCancellation,
                            AirPodsNoiseControlMode::Adaptive,
                        ];
                        if state.allow_off_mode {
                            modes.insert(0, AirPodsNoiseControlMode::Off);
                        }
                        modes
                    });
                }
                if is_airpods {
                    self.sync_ear_activity(&mac, true);
                }
                Task::none()
            }
            Message::TrayTextModeChanged(is_enabled) => {
                self.tray_text_mode = is_enabled;
                self.save_settings();
                Task::none()
            }
            Message::CallAudioChanged(choice) => {
                self.call_audio = choice;
                self.save_settings();
                Task::none()
            }
            Message::LowBatteryNotificationsChanged(enabled) => {
                self.low_battery_notifications = enabled;
                self.save_settings();
                Task::none()
            }
            Message::StartOnLoginChanged(is_enabled) => {
                match set_autostart(is_enabled) {
                    Ok(()) => self.start_on_login = is_enabled,
                    Err(e) => log::error!("Failed to update autostart entry: {}", e),
                }
                Task::none()
            }
            Message::PreferAacChanged(enabled) => {
                self.prefer_aac = enabled;
                self.save_settings();
                Task::none()
            }
            Message::StemControlChanged(is_enabled) => {
                self.stem_control = is_enabled;
                self.save_settings();
                let managers = Arc::clone(&self.device_managers);
                let airpods: Vec<String> = self.devices.iter()
                    .filter(|(_, device)| device.type_ == DeviceType::AirPods)
                    .map(|(mac, _)| mac.clone())
                    .collect();
                crate::utils::spawn_bg(async move {
                    let managers = managers.read().await;
                    let aacp: Vec<_> = airpods.iter()
                        .filter_map(|mac| managers.get(mac).and_then(|m| m.get_aacp()))
                        .collect();
                    drop(managers);
                    for manager in aacp {
                        let mask = if is_enabled { 0x07 } else { 0x00 };
                        if let Err(e) = manager.send_control_command(ControlCommandIdentifiers::StemConfig, &[mask]).await {
                            error!("Failed to update stem press controls: {}", e);
                        }
                    }
                });
                Task::none()
            }
            Message::VendorIdChanged(enabled) => {
                if self.vendor_id_pending || !self.vendor_id_available {
                    return Task::none();
                }
                self.vendor_id_pending = true;
                self.vendor_id_error = None;
                Task::perform(async move {
                    tokio::task::spawn_blocking(move || crate::vendor_id::apply(enabled))
                        .await.unwrap_or_else(|e| Err(format!("Could not update Bluetooth settings: {e}")))
                }, Message::VendorIdFinished)
            }
            Message::VendorIdFinished(result) => {
                self.vendor_id_pending = false;
                match result {
                    Ok(enabled) => self.vendor_id_enabled = enabled,
                    Err(error) => {
                        self.vendor_id_error = Some(error);
                        match crate::vendor_id::status() {
                            Ok(enabled) => self.vendor_id_enabled = enabled,
                            Err(_) => self.vendor_id_available = false,
                        }
                    }
                }
                Task::none()
            }
            Message::AdvancedLoad(mac) => {
                if self.advanced.as_ref().is_some_and(|ui| ui.pending) { return Task::none(); }
                if let Some(ui) = self.advanced.as_mut().filter(|ui| ui.mac == mac) {
                    if ui.has_edits() { return Task::none(); }
                    ui.pending = true;
                    ui.error = None;
                } else {
                    self.advanced = Some(crate::ui::advanced::AdvancedUi::new(mac.clone()));
                }
                let task_mac = mac.clone();
                Task::perform(async move { crate::bluetooth::advanced::load(&task_mac).await },
                    move |result| Message::AdvancedLoaded(mac.clone(), result))
            }
            Message::AdvancedReconnect(mac) => {
                let Some(ui) = self.advanced.as_mut().filter(|ui| ui.mac == mac && ui.can_reconnect())
                    else { return Task::none(); };
                ui.pending = true;
                ui.reconnecting = true;
                ui.error = None;
                let task_mac = mac.clone();
                Task::perform(async move { crate::bluetooth::advanced::reconnect_and_load(&task_mac).await },
                    move |result| Message::AdvancedLoaded(mac.clone(), result))
            }
            Message::AdvancedLoaded(mac, result) => {
                if let Some(ui) = self.advanced.as_mut().filter(|ui| ui.mac == mac) {
                    ui.pending = false;
                    ui.reconnecting = false;
                    match result {
                        Ok(snapshot) => ui.loaded(snapshot),
                        Err(error) => ui.error = Some(error),
                    }
                }
                Task::none()
            }
            Message::AdvancedEdit(profile, edit) => {
                if let Some(ui) = self.advanced.as_mut() {
                    ui.edit(profile, edit);
                }
                Task::none()
            }
            Message::AdvancedApply(profile) => {
                let Some(ui) = &mut self.advanced else { return Task::none(); };
                let Some(changes) = ui.begin_apply(profile) else { return Task::none(); };
                let mac = ui.mac.clone();
                let task_mac = mac.clone();
                Task::perform(async move { crate::bluetooth::advanced::set_fields(&task_mac, profile, changes).await },
                    move |result| Message::AdvancedApplied(mac.clone(), profile, result))
            }
            Message::AdvancedApplied(mac, profile, result) => {
                if let Some(ui) = self.advanced.as_mut().filter(|ui| ui.mac == mac) {
                    ui.finish_apply(profile, result);
                }
                Task::none()
            }
            Message::AdvancedLoud(enabled) => {
                let Some(ui) = self.advanced.as_mut().filter(|s| !s.pending) else { return Task::none(); };
                ui.pending = true;
                ui.error = None;
                let mac = ui.mac.clone();
                let task_mac = mac.clone();
                Task::perform(async move { crate::bluetooth::advanced::set_loud(&task_mac, enabled).await },
                    move |result| Message::AdvancedLoudApplied(mac.clone(), result))
            }
            Message::AdvancedLoudApplied(mac, result) => {
                if let Some(ui) = self.advanced.as_mut().filter(|ui| ui.mac == mac) {
                    ui.pending = false;
                    match result {
                        Ok(value) => ui.loud = Some(Ok(value)),
                        Err(error) => ui.error = Some(error),
                    }
                }
                Task::none()
            }
            Message::GeneralSet(mac, id, value) => {
                if self.general_pending { return Task::none(); }
                let Some(bytes) = crate::ui::general::command_value(id, value) else { return Task::none(); };
                self.general_pending = true;
                self.general_message = None;
                let managers = Arc::clone(&self.device_managers);
                let task_mac = mac.clone();
                Task::perform(async move {
                    let aacp = managers.read().await.get(&task_mac).and_then(|m| m.get_aacp())
                        .ok_or_else(|| "AirPods are not connected.".to_string())?;
                    aacp.send_control_command(id, &bytes).await.map_err(|e| format!("Could not send setting: {e}"))
                }, move |result| Message::GeneralApplied(mac.clone(), id, value, result))
            }
            Message::GeneralApplied(mac, id, value, result) => {
                self.general_pending = false;
                match result {
                    Ok(()) => {
                        if let Some(DeviceState::AirPods(state)) = self.device_states.get_mut(&mac) {
                            state.control_values.insert(id, vec![value]);
                        }
                        self.general_message = Some("Setting sent to AirPods; reconnect to confirm the saved value.".into());
                    }
                    Err(error) => self.general_message = Some(error),
                }
                Task::none()
            }
            Message::HearingPrompt(mac) => {
                self.hearing_confirm = Some(mac);
                Task::none()
            }
            Message::HearingCancel => {
                self.hearing_confirm = None;
                Task::none()
            }
            Message::HearingSet(mac, enabled) => {
                if self.general_pending || (enabled && self.hearing_confirm.as_deref() != Some(mac.as_str())) {
                    return Task::none();
                }
                if let Some(ui) = self.advanced.as_mut().filter(|ui| ui.mac == mac) {
                    if ui.pending || ui.has_edits() {
                        self.general_message = Some("Finish applying or revert your equalizer changes before switching hearing aid mode.".into());
                        return Task::none();
                    }
                    ui.pending = true;
                }
                self.hearing_confirm = None;
                self.general_pending = true;
                self.general_message = None;
                let managers = Arc::clone(&self.device_managers);
                let task_mac = mac.clone();
                Task::perform(async move {
                    let aacp = managers.read().await.get(&task_mac).and_then(|m| m.get_aacp())
                        .ok_or_else(|| "AirPods are not connected.".to_string())?;
                    if enabled {
                        crate::bluetooth::advanced::set_fields(&task_mac, Profile::Transparency, [(0, 0.0)].into()).await
                            .map_err(|e| format!("Could not check or disable customized transparency; hearing aid was not enabled: {e}"))?;
                    }
                    aacp.send_control_command(ControlCommandIdentifiers::HearingAid, &[1, if enabled { 1 } else { 2 }]).await
                        .map_err(|e| format!("Could not send hearing aid setting: {e}. Customized transparency may already have changed."))?;
                    aacp.send_control_command(ControlCommandIdentifiers::HearingAssistConfig, &[if enabled { 1 } else { 2 }]).await
                        .map_err(|e| format!("Hearing aid setting was only partly sent: {e}. Reconnect to check its state."))?;
                    Ok(())
                }, move |result| Message::HearingApplied(mac.clone(), enabled, result))
            }
            Message::HearingApplied(mac, enabled, result) => {
                self.general_pending = false;
                if let Some(ui) = self.advanced.as_mut().filter(|ui| ui.mac == mac) {
                    ui.pending = false;
                }
                match result {
                    Ok(()) => {
                        if let Some(DeviceState::AirPods(state)) = self.device_states.get_mut(&mac) {
                            state.control_values.insert(ControlCommandIdentifiers::HearingAid, vec![1, if enabled { 1 } else { 2 }]);
                            state.control_values.insert(ControlCommandIdentifiers::HearingAssistConfig, vec![if enabled { 1 } else { 2 }]);
                        }
                        if self.advanced.as_ref().is_some_and(|ui| ui.mac == mac) {
                            self.advanced = None;
                        }
                        self.general_message = Some("Hearing aid request sent. Reconnect to confirm the saved state.".into());
                    }
                    Err(error) => self.general_message = Some(error),
                }
                Task::none()
            }
            Message::HiResChanged(enabled) => {
                if self.hires_pending { return Task::none(); }
                self.hires_pending = true;
                self.hires_error = None;
                let managers = Arc::clone(&self.device_managers);
                let connected = self.bluetooth_state.connected_devices.clone();
                Task::perform(async move {
                    let devices: Vec<_> = {
                        let managers = managers.read().await;
                        connected.iter().filter_map(|mac| managers.get(mac).and_then(|m| m.get_aacp())).collect()
                    };
                    for manager in devices {
                        manager.set_hires_mic_enabled(enabled).await?;
                        if enabled { break; } // one virtual source per session
                    }
                    if !enabled {
                        tokio::task::spawn_blocking(|| crate::audio::wireplumber::remove()).await
                            .map_err(|e| e.to_string())??;
                    }
                    Ok(())
                }, move |result| Message::HiResFinished(enabled, result))
            }
            Message::HiResFinished(enabled, result) => {
                self.hires_pending = false;
                match result {
                    Ok(()) => { self.hires_enabled = enabled; self.save_settings(); }
                    Err(error) => self.hires_error = Some(error),
                }
                Task::none()
            }
            Message::HiResAgcChanged(enabled) => { self.hires_agc = enabled; self.save_settings(); Task::none() }
            Message::HiResResetChanged(enabled) => { self.hires_reset = enabled; self.save_settings(); Task::none() }
            Message::HiResPauseConvoChanged(enabled) => { self.hires_pause_convo = enabled; self.save_settings(); Task::none() }
            Message::HiResTick => Task::none(),
        }
    }

    fn view(&self, _id: window::Id) -> Element<'_, Message> {
        let devices_list = &self.devices;
        let compact = self.is_compact();
        let (title, body): (String, Element<'_, Message>) = match &self.selected_tab {
            Tab::Device(id) if id == "none" => (
                "Overview".to_string(),
                container(
                    column![
                        components::glyph::icon(components::glyph::AIRPODS, 48),
                        text("No device selected").size(16).font(components::bold()),
                        text("Connect your AirPods and they'll appear in the sidebar.")
                            .size(13)
                            .style(components::muted_text)
                            .align_x(Center),
                    ]
                    .spacing(8)
                    .align_x(Center),
                )
                .center_x(Length::Fill)
                .padding(40)
                .into(),
            ),
            Tab::Device(id) => ("Overview".to_string(), self.device_page(id, devices_list)),
            Tab::Settings => ("Settings".to_string(), self.settings_page()),
            Tab::Pair => ("Pair new AirPods".to_string(), self.pair_page()),
            Tab::AddDevice => ("Add device".to_string(), self.add_device_view(devices_list)),
        };
        let header = if matches!(&self.selected_tab, Tab::Device(id) if matches!(self.device_states.get(id), Some(DeviceState::AirPods(_)))) {
            let panes = components::segmented(vec![
                (Pane::Audio, "Audio".into()), (Pane::Controls, "Controls".into()),
                (Pane::Hearing, "Hearing".into()),
            ], Some(self.pane), Message::SelectPane);
            container(container(panes).max_width(400)).padding([12, 12]).center_x(Length::Fill).into()
        } else { components::page_header(title, None) };
        row![
            container(self.sidebar(devices_list))
                .style(|theme: &Theme| container::Style::default().background(theme.palette().text.scale_alpha(0.035)))
                .width(if compact { SIDEBAR_COMPACT } else { SIDEBAR_WIDTH })
                .height(Length::Fill),
            rule::vertical(1).style(|theme: &Theme| rule::Style {
                color: theme.extended_palette().background.base.text.scale_alpha(0.08),
                radius: Radius::from(0.0),
                fill_mode: FillMode::Full,
                snap: true,
            }),
            column![
                header,
                scrollable(container(container(body).max_width(800)).center_x(Length::Fill)).id("page").height(Length::Fill),
            ]
            .width(Length::Fill),
        ]
        .into()
    }

    fn theme(&self, _id: window::Id) -> Option<Theme> {
        match (self.selected_theme, self.system_dark) {
            // Choose explicitly; see ui::system_theme for why not to leave it to iced.
            (MyTheme::System, Some(true)) | (MyTheme::Dark, _) => Some(components::appearance(true)),
            (MyTheme::System, _) | (MyTheme::Light, _) => Some(components::appearance(false)),
            _ => self.selected_theme.to_theme(),
        }
    }

    fn subscription(&self) -> Subscription<Message> {
        Subscription::batch([
            window::close_events().map(Message::WindowClosed),
            Subscription::run(shared_status_stream),
            window::resize_events().map(|(_, size)| Message::WindowResized(size.width)),
            Subscription::run(crate::ui::system_theme::changes).map(Message::SystemDarkChanged),
            Subscription::run(bluetooth_power_stream).map(Message::BluetoothPowered),
            if self.hires_enabled && self.window.is_some() {
                iced::time::every(std::time::Duration::from_millis(500)).map(|_| Message::HiResTick)
            } else { Subscription::none() },
            if self
                .ear_animations
                .values()
                .any(|animation| animation.is_animating(iced::time::Instant::now()))
            {
                iced::time::every(std::time::Duration::from_millis(16))
                    .map(|_| Message::EarbudAnimationTick)
            } else {
                Subscription::none()
            },
        ])
    }
}

impl App {
    fn sync_ear_activity(&mut self, mac: &str, animate: bool) {
        let activity = match self.device_states.get(mac) {
            Some(DeviceState::AirPods(state)) => ear_activity(&state.ear_status, state.primary_bud),
            _ => return,
        };
        if animate
            && let Some(animation) = self.ear_animations.get_mut(mac)
        {
            animation.retarget(activity, iced::time::Instant::now());
        } else {
            self.ear_animations
                .insert(mac.to_string(), EarbudAnimation::settled(activity));
        }
    }

    fn refresh_heart_rate_history(&mut self) {
        self.heart_rate_sessions =
            heart_rate_store::load_sessions(heart_rate_store::MAX_SESSIONS);
        if let HeartRateHistorySelection::Session(id) = self.heart_rate_selection
            && !self.heart_rate_sessions.iter().any(|session| session.id == id)
        {
            self.heart_rate_selection = HeartRateHistorySelection::Live;
            self.heart_rate_history_samples.clear();
        }
    }

    fn refresh_heart_rate_export_bounds(&mut self) {
        if self.heart_rate_export_from_custom && self.heart_rate_export_to_custom {
            return;
        }
        if let Some((start, end)) = heart_rate_store::time_bounds() {
            if !self.heart_rate_export_from_custom {
                self.heart_rate_export_from =
                    crate::utils::format_local_datetime_input(start);
            }
            if !self.heart_rate_export_to_custom {
                self.heart_rate_export_to = crate::utils::format_local_datetime_input(end);
            }
        }
    }

    /// Saves a live case reading (not one the AirPods merely remember).
    fn remember_case(&mut self, mac: &str, case: &BatteryInfo) {
        if case.status == BatteryStatus::Disconnected {
            return;
        }
        let now = crate::utils::now_unix();
        let reading = crate::utils::SavedCase {
            level: case.level,
            charging: case.status == BatteryStatus::Charging,
            at: now,
        };
        let unchanged = self.saved_cases.get(mac).is_some_and(|prev| {
            prev.level == reading.level && prev.charging == reading.charging && now.saturating_sub(prev.at) < 60
        });
        if !unchanged {
            self.saved_cases.insert(mac.to_string(), reading);
            crate::utils::save_last_cases(&self.saved_cases);
        }
    }

    fn is_compact(&self) -> bool {
        self.window_width < COMPACT_BELOW
    }

    /// Writes app settings, keeping keys this window doesn't know about.
    fn save_settings(&self) {
        let path = get_app_settings_path();
        let mut settings = std::fs::read_to_string(&path)
            .ok()
            .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
            .filter(|v| v.is_object())
            .unwrap_or_else(|| serde_json::json!({}));
        merge_settings(&mut settings, serde_json::json!({
            "theme": self.selected_theme,
            "tray_text_mode": self.tray_text_mode,
            "stem_control": self.stem_control,
            "prefer_aac": self.prefer_aac,
            "low_battery_notifications": self.low_battery_notifications,
            "call_audio": self.call_audio,
            "hires_mic_enabled": self.hires_enabled,
            "hires_mic_agc": self.hires_agc,
            "hires_mic_a2dp_reset": self.hires_reset,
            "hires_mic_pause_convo": self.hires_pause_convo,
            "heart_rate_enabled": self.heart_rate_enabled,
        }));
        debug!("Writing settings to {}: {}", path.display(), settings);
        if let Err(e) = std::fs::write(&path, settings.to_string()) {
            error!("Failed to save settings: {}", e);
        }
    }

    /// Current name: the live one from the AirPods (updated on rename), falling
    /// back to the saved one.
    fn device_name(&self, mac: &str, devices_list: &HashMap<String, DeviceData>) -> Option<String> {
        match self.device_states.get(mac) {
            Some(DeviceState::AirPods(state)) if !state.device_name.is_empty() => {
                Some(state.device_name.clone())
            }
            _ => devices_list.get(mac).map(|d| d.name.clone()),
        }
    }

    fn connected_device_name(&self, devices_list: &HashMap<String, DeviceData>) -> Option<String> {
        self.bluetooth_state
            .connected_devices
            .iter()
            .find_map(|mac| self.device_name(mac, devices_list))
    }

    /// Short battery summary for the sidebar, e.g. "L 99% · R 98% · Case 31%".
    fn battery_summary(&self, mac: &str) -> String {
        match self.device_states.get(mac) {
            Some(DeviceState::AirPods(state)) => {
                let b = &state.battery;
                let level = |c: BatteryComponent| {
                    b.iter().find(|x| x.component == c).map(|x| format!("{}%", x.level))
                };
                if let Some(h) = level(BatteryComponent::Headphone) {
                    return h;
                }
                let parts: Vec<String> = [("L", BatteryComponent::Left), ("R", BatteryComponent::Right), ("Case", BatteryComponent::Case)]
                    .iter()
                    .filter_map(|(n, c)| level(*c).map(|l| format!("{n} {l}")))
                    .collect();
                if parts.is_empty() { "Connected".to_string() } else { parts.join(" · ") }
            }
            _ => "Connected".to_string(),
        }
    }

    fn sidebar(&self, devices_list: &HashMap<String, DeviceData>) -> Element<'_, Message> {
        let compact = self.is_compact();
        let connected_name = self.connected_device_name(devices_list);
        let icon = svg(svg::Handle::from_memory(include_bytes!("../../assets/icon.svg").as_slice()))
            .width(32)
            .height(32);
        let header: Element<'_, Message> = if compact {
            container(icon).center_x(Length::Fill).into()
        } else {
            row![
                icon,
                column![
                    text("LibrePods").size(16).font(components::bold()),
                    text(if connected_name.is_some() { "Connected" } else { "No device connected" })
                        .size(12)
                        .style(components::muted_text),
                ]
                .spacing(1),
            ]
            .spacing(10)
            .align_y(Center)
            .padding([4, 6])
            .into()
        };

        let mut devices = column![].spacing(4);
        if !compact {
            devices = devices.push(
                text("My Devices").size(13).font(components::bold()).style(components::muted_text),
            );
        }
        let mut devices_vec: Vec<(&String, &DeviceData)> = devices_list.iter().collect();
        devices_vec.sort_by(|a, b| a.1.name.cmp(&b.1.name));
        for (mac, device) in devices_vec {
            let connected = self.bluetooth_state.connected_devices.contains(mac);
            let icon = match device.type_ {
                DeviceType::AirPods => components::glyph::AIRPODS,
                _ => components::glyph::HEADPHONES,
            };
            devices = devices.push(components::nav_item(
                icon,
                self.device_name(mac, devices_list).unwrap_or_else(|| device.name.clone()),
                Some(if connected { self.battery_summary(mac) } else { "Not connected".to_string() }),
                self.selected_tab == Tab::Device(mac.clone()),
                Message::SelectTab(Tab::Device(mac.clone())),
                compact,
            ));
        }
        if devices_list.is_empty() && !compact {
            devices = devices.push(
                text("Connect your AirPods to get started.").size(12).style(components::muted_text),
            );
        }

        // Device status is already on each device item; the footer only warns
        // about Bluetooth being off, which nothing else shows.
        let warning_style = |theme: &Theme| text::Style {
            color: Some(theme.extended_palette().warning.base.color),
        };
        let bluetooth_off = self.bluetooth_on == Some(false);
        let mut footer = column![].spacing(4).padding(if compact { [4, 0] } else { [4, 6] });
        if bluetooth_off {
            footer = footer.push(if compact {
                Element::from(container(components::glyph::icon(components::glyph::WARNING, 18)).center_x(Length::Fill))
            } else {
                row![components::glyph::icon(components::glyph::WARNING, 16),
                    text("Bluetooth is off").size(12).style(warning_style)]
                    .align_y(Center).spacing(6).into()
            });
        }
        if !compact {
            footer = footer.push(
                text(format!("LibrePods v{}", env!("CARGO_PKG_VERSION"))).size(11).style(components::muted_text),
            );
        }

        column![
            header,
            Space::new().height(16),
            devices,
            Space::new().height(8),
            components::nav_item(
                components::glyph::PAIR,
                "Pair new AirPods".to_string(),
                None,
                self.selected_tab == Tab::Pair,
                Message::SelectTab(Tab::Pair),
                compact,
            ),
            Space::new().height(Length::Fill),
            components::nav_item(
                components::glyph::GEAR,
                "Settings".to_string(),
                None,
                self.selected_tab == Tab::Settings,
                Message::SelectTab(Tab::Settings),
                compact,
            ),
            Space::new().height(8),
            footer,
        ]
        .padding(if compact { 8 } else { 12 })
        .into()
    }

    fn device_page<'a>(&'a self, id: &'a str, devices_list: &HashMap<String, DeviceData>) -> Element<'a, Message> {
        let centered = |msg: &'a str| -> Element<'a, Message> {
            container(text(msg).size(15).style(components::muted_text))
                .center_x(Length::Fill)
                .padding(40)
                .into()
        };
        match devices_list.get(id).map(|d| d.type_.clone()) {
            Some(DeviceType::AirPods) => match self.device_states.get(id) {
                Some(DeviceState::AirPods(state)) => {
                    let last_case = self.saved_cases.get(id).map(|c| {
                        (
                            BatteryInfo { component: BatteryComponent::Case, level: c.level, status: BatteryStatus::Disconnected },
                            crate::utils::format_age(crate::utils::now_unix().saturating_sub(c.at)),
                        )
                    });
                    let heart_rate = HeartRateView {
                        live: self
                            .heart_rate_live
                            .get(id)
                            .map(Vec::as_slice)
                            .unwrap_or(&[]),
                        sessions: &self.heart_rate_sessions,
                        selection: self.heart_rate_selection,
                        history: &self.heart_rate_history_samples,
                        export: HeartRateExportView {
                            from: &self.heart_rate_export_from,
                            to: &self.heart_rate_export_to,
                            pending: self.heart_rate_export_pending,
                            status: self.heart_rate_export_status.as_ref(),
                        },
                    };
                    let now = iced::time::Instant::now();
                    let earbuds = self
                        .ear_animations
                        .get(id)
                        .map(|animation| animation.visual(now))
                        .unwrap_or_else(|| {
                            EarbudVisual::from_activity(ear_activity(
                                &state.ear_status,
                                state.primary_bud,
                            ))
                        });
                    airpods_view(
                        id,
                        devices_list,
                        state,
                        earbuds,
                        self.pane,
                        self.about_expanded,
                        last_case,
                        self.is_compact(),
                        self.advanced.as_ref(),
                        self.general_message.as_deref(),
                        self.hearing_confirm.as_deref() == Some(id),
                        heart_rate,
                    )
                }
                _ if self.advanced.as_ref().is_some_and(|ui| ui.mac == id && ui.reconnecting) => {
                    centered("Reconnecting to load hearing and transparency controls…")
                }
                _ if self.bluetooth_state.connected_devices.iter().any(|m| m == id) => {
                    centered("Connecting to your AirPods…")
                }
                _ => self.not_connected_card(id, devices_list),
            },
            Some(DeviceType::Nothing) => {
                // Never block the UI thread on the managers lock; retry on the next redraw.
                let att = self.device_managers.try_read().ok().and_then(|m| m.get(id).and_then(|m| m.get_att()));
                match (self.device_states.get(id), att) {
                    (Some(DeviceState::Nothing(state)), Some(att)) => {
                        nothing_view(id, devices_list, state, att).into()
                    }
                    _ => centered("Waiting for the device to connect…"),
                }
            }
            None => centered("Unsupported device"),
        }
    }

    /// Shown when saved AirPods aren't connected, e.g. after switching to an iPhone.
    fn not_connected_card<'a>(&'a self, mac: &'a str, devices_list: &HashMap<String, DeviceData>) -> Element<'a, Message> {
        let name = self.device_name(mac, devices_list).unwrap_or_else(|| "AirPods".to_string());
        let connecting = self.connecting.contains(mac);
        let mut info = column![
            text(name).size(22).font(components::bold()),
            components::chip("Not connected".to_string(), Some(iced::Color::from_rgb8(0x9a, 0x9a, 0x9a))),
            text("They may be connected to another device, like your iPhone. Take them out of the case and connect them here.")
                .size(13)
                .style(components::muted_text),
        ]
        .spacing(8)
        .width(Length::Fill);
        if let Some(err) = self.connect_errors.get(mac) {
            info = info.push(text(err.clone()).size(13).style(|theme: &Theme| text::Style {
                color: Some(theme.extended_palette().danger.base.color),
            }));
        }
        let connect = button(
            text(if connecting { "Connecting…" } else { "Connect" })
                .size(14)
                .align_x(Center)
                .width(Length::Fill),
        )
        .width(140)
        .padding([8, 16])
        .style(|theme: &Theme, status| {
            let p = theme.extended_palette();
            let bg = match status {
                button::Status::Hovered => p.primary.strong.color,
                button::Status::Disabled => p.primary.weak.color,
                _ => p.primary.base.color,
            };
            button::Style {
                background: Some(Background::Color(bg)),
                text_color: p.primary.base.text,
                border: Border::default().rounded(10),
                ..Default::default()
            }
        })
        .on_press_maybe((!connecting).then(|| Message::ConnectDevice(mac.to_string())));
        let icon = container(crate::ui::airpods::product(84))
            .center_x(84)
            .center_y(84);
        // Narrow windows: stack, so the name and hint keep their width.
        let content: Element<'_, Message> = if self.is_compact() {
            column![icon, info, connect].spacing(14).into()
        } else {
            row![icon, info, connect].spacing(20).align_y(Center).into()
        };
        column![components::card(content).padding(20)]
            .padding(if self.is_compact() { [16, 12] } else { [20, 24] })
            .into()
    }

    fn pair_page(&self) -> Element<'_, Message> {
        let searching = matches!(self.pairing, Some(None));
        let steps = [
            "1. If the AirPods are connected to your iPhone, turn off Bluetooth on the iPhone.",
            "2. Put both AirPods in the case and open the lid near this computer.",
            "3. Hold the button on the back of the case until the light flashes white.",
            "4. Press Start pairing.",
        ];
        let mut instructions = column![].spacing(6);
        for step in steps {
            instructions = instructions.push(text(step).size(14));
        }
        let start = button(
            text(if searching { "Searching…" } else { "Start pairing" })
                .size(14)
                .align_x(Center)
                .width(Length::Fill),
        )
        .width(160)
        .padding([8, 16])
        .style(|theme: &Theme, status| {
            let p = theme.extended_palette();
            button::Style {
                background: Some(Background::Color(match status {
                    button::Status::Hovered => p.primary.strong.color,
                    button::Status::Disabled => p.primary.weak.color,
                    _ => p.primary.base.color,
                })),
                text_color: p.primary.base.text,
                border: Border::default().rounded(10),
                ..Default::default()
            }
        })
        .on_press_maybe((!searching).then_some(Message::StartPairing));
        let mut body = column![
            components::card(column![instructions, start].spacing(16)).padding(20),
        ]
        .spacing(12);
        let status: Option<(String, bool)> = match &self.pairing {
            Some(None) => Some(("Searching for AirPods in pairing mode (up to a minute)…".to_string(), true)),
            Some(Some(Ok(name))) => Some((format!("{name} paired. They'll appear in the sidebar once connected."), true)),
            Some(Some(Err(e))) => Some((e.clone(), false)),
            None => None,
        };
        if let Some((msg, ok)) = status {
            body = body.push(text(msg).size(13).style(move |theme: &Theme| text::Style {
                color: Some(if ok {
                    components::muted(theme)
                } else {
                    theme.extended_palette().danger.base.color
                }),
            }));
        }
        body = body.push(
            text("LibrePods pairs over classic Bluetooth (BR/EDR). Pairing through the AirPods' \"Find My\" identity is what usually makes pairing fail on Linux.")
                .size(12)
                .style(components::muted_text),
        );
        body.padding(if self.is_compact() { [16, 12] } else { [20, 24] }).into()
    }

    fn settings_page(&self) -> Element<'_, Message> {
        let compact = self.is_compact();
        fn wide_row<'a>(compact: bool, title: &'a str, sub: Option<String>, control: Element<'a, Message>) -> Element<'a, Message> {
            if compact {
                components::stacked_row(title, sub, control)
            } else {
                components::setting_row(title, sub, control)
            }
        }
        let theme_choice = match self.selected_theme {
            t @ (MyTheme::System | MyTheme::Light | MyTheme::Dark) => Some(t),
            _ => None,
        };
        let mic_status = if !self.hires_enabled {
            "Off".to_string()
        } else if let Ok(managers) = self.device_managers.try_read() {
            match self.bluetooth_state.connected_devices.iter().find_map(|mac| managers.get(mac).and_then(|m| m.get_aacp())) {
                Some(aacp) if aacp.mic_active() && aacp.mic_has_audio() => format!("In use by {} · level {:.0}%", aacp.mic_app().unwrap_or_else(|| "an application".into()), (aacp.mic_level().clamp(0.0, 1.0)) * 100.0),
                Some(aacp) if aacp.mic_active() => "Waiting for microphone audio from AirPods".to_string(),
                Some(aacp) if aacp.hires_mic_armed() => "Ready · select your AirPods in your recording app".to_string(),
                Some(_) => "Unavailable · reconnect AirPods or toggle this setting".to_string(),
                None => "Waiting for AirPods to connect".to_string(),
            }
        } else { "Checking microphone…".to_string() };
        column![

            components::section("General", {
                let control = toggler(self.bluetooth_on.unwrap_or(false))
                    .style(crate::ui::components::switch)
                    .size(22);
                let control = if self.bluetooth_pending.is_some() || self.bluetooth_on.is_none() {
                    control
                } else {
                    control.on_toggle(Message::BluetoothToggle)
                };
                let subtitle = match self.bluetooth_pending {
                    Some(true) => "Turning Bluetooth on…".to_string(),
                    Some(false) => "Turning Bluetooth off…".to_string(),
                    None => "Turn the Bluetooth adapter on or off. AirPods audio stops while Bluetooth is off.".to_string(),
                };
                let mut rows = vec![wide_row(compact, "Bluetooth", Some(subtitle), control.into())];
                if let Some(error) = &self.bluetooth_error {
                    rows.push(
                        container(
                            text(error.clone()).size(12).style(|theme: &Theme| text::Style {
                                color: Some(theme.extended_palette().danger.base.color),
                            }),
                        )
                        .padding([0, 16])
                        .into(),
                    );
                }
                rows.push(components::setting_row(
                    "Start on login",
                    Some("Launch LibrePods minimized to the tray when you log in.".to_string()),
                    toggler(self.start_on_login).style(crate::ui::components::switch).on_toggle(Message::StartOnLoginChanged).size(22),
                ));
                rows
            }),
            components::section("Appearance", vec![
                wide_row(
                    compact,
                    "Colors",
                    None,
                    container(components::segmented(
                        vec![
                            (MyTheme::System, "System".to_string()),
                            (MyTheme::Light, "Light".to_string()),
                            (MyTheme::Dark, "Dark".to_string()),
                        ],
                        theme_choice,
                        Message::ThemeSelected,
                    ))
                    .width(if compact { Length::Fill } else { Length::Fixed(260.0) })
                    .into(),
                ),
                wide_row(
                    compact,
                    "More themes",
                    Some("Dracula, Nord, Catppuccin, Tokyo Night and more.".to_string()),
                    combo_box(
                        &self.theme_state,
                        "Select theme",
                        Some(&self.selected_theme),
                        Message::ThemeSelected,
                    )
                    .width(if compact { Length::Fill } else { Length::Fixed(200.0) })
                    .into(),
                ),
            ]),
            components::section("Calls (advanced)", {
                let mut rows = vec![wide_row(
                    compact,
                    "Call audio",
                    Some(
                        match self.call_audio {
                            crate::utils::CallAudio::Auto => "Recommended. Keeps the system's call codec. LibrePods still fixes calls that drop to music mode mid-call.",
                            crate::utils::CallAudio::Reliable => "mSBC, applied when a call starts. Doesn't work on every Bluetooth adapter and can leave calls silent.",
                            crate::utils::CallAudio::Quality => "The best codec your system offers (LC3 on recent PipeWire), applied when a call starts.",
                            crate::utils::CallAudio::Compatible => "CVSD (phone quality), applied when a call starts. Doesn't work on every Bluetooth adapter and can leave calls silent.",
                        }
                        .to_string(),
                    ),
                    {
                        use crate::utils::CallAudio::*;
                        let choices = vec![
                            (Auto, "Automatic".to_string()), (Reliable, "Reliable".to_string()),
                            (Quality, "Quality".to_string()), (Compatible, "Compatible".to_string()),
                        ];
                        let picker = |items| components::segmented(items, Some(self.call_audio), Message::CallAudioChanged);
                        if compact {
                            column![picker(choices[..2].to_vec()), picker(choices[2..].to_vec())].spacing(4).into()
                        } else {
                            container(picker(choices)).width(380).into()
                        }
                    },
                )];
                // Tell the user when their choice was found not to work.
                if let Some(target) = self.call_audio.profile()
                    && crate::media_controller::silent_call_profiles().iter().any(|p| p == target)
                {
                    rows.push(
                        container(
                            text("This option didn't work on your AirPods during the last call, so LibrePods isn't applying it. Choose it again to retry, or use Automatic.")
                                .size(12)
                                .style(|theme: &Theme| text::Style {
                                    color: Some(theme.extended_palette().warning.base.color),
                                }),
                        )
                        .padding([0, 16])
                        .into(),
                    );
                }
                rows.push(
                    container(
                        text("Changes take effect on your next call.")
                            .size(12)
                            .style(components::muted_text),
                    )
                    .padding(iced::Padding { top: 0.0, right: 16.0, bottom: 12.0, left: 16.0 })
                    .into(),
                );
                rows
            }),
            components::section("High-resolution microphone", {
                let control = toggler(self.hires_enabled).style(crate::ui::components::switch).size(22);
                let control = if self.hires_pending { control } else { control.on_toggle(Message::HiResChanged) };
                let mut rows = vec![
                    components::setting_row("AirPods high-resolution microphone",
                        Some(format!("{mic_status}. Audio is captured only while an app uses this input.")), control),
                    components::setting_row("Automatic microphone gain",
                        Some("Adjust microphone level automatically; changes apply to the next recording.".into()),
                        toggler(self.hires_agc).style(crate::ui::components::switch).on_toggle(Message::HiResAgcChanged).size(22)),
                    components::setting_row("Restore both earbuds after recording",
                        Some("Reconnects audio after microphone use; briefly interrupts playback.".into()),
                        toggler(self.hires_reset).style(crate::ui::components::switch).on_toggle(Message::HiResResetChanged).size(22)),
                    components::setting_row("Pause Conversation Awareness during recording",
                        Some("Restore its previous setting after recording stops.".into()),
                        toggler(self.hires_pause_convo).style(crate::ui::components::switch).on_toggle(Message::HiResPauseConvoChanged).size(22)),
                ];
                if let Some(error) = &self.hires_error {
                    rows.push(container(text(error.clone()).size(12).style(|theme: &Theme| text::Style {
                        color: Some(theme.extended_palette().danger.base.color),
                    })).padding([0, 16]).into());
                }
                rows
            }),
            components::section("Notifications", vec![
                components::setting_row(
                    "Low battery",
                    Some("Notify when an AirPod or the case drops to 20% and 10%.".to_string()),
                    toggler(self.low_battery_notifications).style(crate::ui::components::switch)
                        .on_toggle(Message::LowBatteryNotificationsChanged)
                        .size(22),
                ),
            ]),
            components::section("Tray", vec![
                components::setting_row(
                    "Show battery as text",
                    Some("Use a number instead of a ring for the tray icon.".to_string()),
                    toggler(self.tray_text_mode).style(crate::ui::components::switch).on_toggle(Message::TrayTextModeChanged).size(22),
                ),
            ]),
            components::section("Controls", vec![
                components::setting_row(
                    "Prefer AAC codec",
                    Some("Prefer AAC for Bluetooth audio when available.".to_string()),
                    toggler(self.prefer_aac).style(crate::ui::components::switch).on_toggle(Message::PreferAacChanged).size(22),
                ),
                components::setting_row(
                    "AirPods press controls",
                    Some("Single press: play or pause. Double press: next track. Triple press: previous track. Press and hold: change noise control. Turn off to use desktop media controls instead.".to_string()),
                    toggler(self.stem_control).style(crate::ui::components::switch).on_toggle(Message::StemControlChanged).size(22),
                ),
            ]),
            components::section("Bluetooth (advanced)", {
                let control = toggler(self.vendor_id_enabled).style(crate::ui::components::switch).size(22);
                let control = if self.vendor_id_pending || !self.vendor_id_available {
                    control
                } else {
                    control.on_toggle(Message::VendorIdChanged)
                };
                let mut rows = vec![components::setting_row(
                    "Apple Vendor ID spoofing",
                    Some("Identifies this computer as an Apple device to all Bluetooth devices. Requires administrator authorization and restarts Bluetooth. Some devices may disconnect or need re-pairing.".to_string()),
                    control,
                )];
                if self.vendor_id_pending {
                    rows.push(container(text("Waiting for authorization and Bluetooth restart…").size(12).style(components::muted_text)).padding([0, 16]).into());
                }
                if let Some(error) = &self.vendor_id_error {
                    rows.push(container(text(error.clone()).size(12).style(|theme: &Theme| text::Style {
                        color: Some(theme.extended_palette().danger.base.color),
                    })).padding([0, 16]).into());
                }
                rows
            }),
        ]
        .spacing(20)
        .padding(if compact { [16, 12] } else { [20, 24] })
        .into()
    }

    /// Kept from the previous UI; not reachable yet (no "add device" entry point).
    fn add_device_view(&self, devices_list: &HashMap<String, DeviceData>) -> Element<'_, Message> {
        container(
            column![
                text("Pick a paired device to add:").size(18),
                Space::new().height(Length::from(10)),
                {
                    let mut list_col = column![].spacing(12);
                    for device in self.paired_devices.clone() {
                        if !devices_list.contains_key(&device.1.to_string()) {
                            let mut item_col = column![].spacing(8);
                            let mut row_elements = vec![
                                column![
                                    text(device.0.to_string()).size(16),
                                    text(device.1.to_string()).size(12)
                                ].into(),
                                Space::new().height(Length::Fill).into(),
                            ];
                            if !matches!(&self.pending_add_device, Some((_, addr)) if addr == &device.1) {
                                row_elements.push(
                                    button(
                                        text("Add").size(14).width(120).align_y(Center).align_x(Center)
                                    )
                                        .style(
                                            |theme: &Theme, _status| {
                                                let mut style = Style::default();
                                                style.text_color = theme.palette().text;
                                                style.background = Some(Background::Color(theme.palette().primary.scale_alpha(0.5)));
                                                style.border = Border {
                                                    width: 1.0,
                                                    color: theme.palette().primary,
                                                    radius: Radius::from(8.0),
                                                };
                                                style
                                            }
                                        )
                                        .padding(8)
                                        .on_press(Message::StartAddDevice(device.0.clone(), device.1))
                                        .into()
                                );
                            }
                            item_col = item_col.push(row(row_elements).align_y(Center));

                            if let Some((_, pending_addr)) = &self.pending_add_device
                                && pending_addr == &device.1 {
                                    item_col = item_col.push(
                                        row![
                                            text("Device Type:").size(16),
                                            Space::new().width(Length::Fill),
                                            combo_box(
                                                &self.device_type_state,
                                                "Select device type",
                                                self.selected_device_type.as_ref(),
                                                Message::SelectDeviceType
                                            )
                                                .input_style(
                                                    |theme: &Theme, _status| {
                                                        text_input::Style {
                                                            background: Background::Color(theme.palette().background),
                                                            border: Border {
                                                                width: 1.0,
                                                                color: theme.palette().text,
                                                                radius: Radius::from(8.0),
                                                            },
                                                            icon: Default::default(),
                                                            placeholder: theme.palette().text.scale_alpha(0.5),
                                                            value: theme.palette().text,
                                                            selection: theme.palette().primary
                                                        }
                                                    }
                                                )
                                                .menu_style(
                                                    |theme: &Theme| {
                                                        menu::Style {
                                                            background: Background::Color(theme.palette().background),
                                                            border: Border {
                                                                width: 1.0,
                                                                color: theme.palette().text,
                                                                radius: Radius::from(8.0)
                                                            },
                                                            text_color: theme.palette().text,
                                                            selected_text_color: theme.palette().text,
                                                            selected_background: Background::Color(theme.palette().primary.scale_alpha(0.3)),
                                                            shadow: Default::default()
                                                        }
                                                    }
                                                )
                                                .width(Length::from(200))
                                        ]
                                    );
                                    item_col = item_col.push(
                                        row![
                                            Space::new().width(Length::Fill),
                                            button(text("Cancel").size(16).width(Length::Fill).center())
                                                .on_press(Message::CancelAddDevice)
                                                .style(|theme: &Theme, _status| {
                                                    let mut style = Style::default();
                                                    style.background = Some(Background::Color(theme.palette().primary.scale_alpha(0.1)));
                                                    style.text_color = theme.palette().text;
                                                    style.border = Border::default().rounded(8.0);
                                                    style
                                                })
                                                .width(Length::from(120))
                                                .padding(4),
                                            Space::new().width(Length::from(20)),
                                            button(text("Add Device").size(16).width(Length::Fill).center())
                                                .on_press(Message::ConfirmAddDevice)
                                                .style(|theme: &Theme, _status| {
                                                    let mut style = Style::default();
                                                    style.background = Some(Background::Color(theme.palette().primary.scale_alpha(0.3)));
                                                    style.text_color = theme.palette().text;
                                                    style.border = Border::default().rounded(8.0);
                                                    style
                                                })
                                                .width(Length::from(120))
                                                .padding(4),
                                        ]
                                        .align_y(Center)
                                        .width(Length::Fill)
                                    );
                                }
                            list_col = list_col.push(
                                container(item_col)
                                    .padding(8)
                                    .style(
                                        |theme: &Theme| {
                                            let mut style = container::Style::default();
                                            style.background = Some(Background::Color(theme.palette().primary.scale_alpha(0.1)));
                                            let mut border = Border::default();
                                            border.color = theme.palette().text;
                                            style.border = border.rounded(8);
                                            style
                                        }
                                    )
                            );
                        }
                    }
                    if self.paired_devices.iter().all(|device| devices_list.contains_key(&device.1.to_string())) && self.pending_add_device.is_none() {
                        list_col = list_col.push(
                            container(
                                text("No new paired devices found. All paired devices are already added.").size(16)
                            )
                            .width(Length::Fill)
                        );
                    }
                    scrollable(list_col)
                        .height(Length::Fill)
                        .width(Length::Fill)
                }
            ]
        )
        .padding(20)
        .height(Length::Fill)
        .width(Length::Fill)
        .into()
    }
}

/// Reports whether a Bluetooth adapter exists and is powered, on change.
fn bluetooth_power_stream() -> impl futures::Stream<Item = bool> {
    iced::stream::channel(4, async |mut out: futures::channel::mpsc::Sender<bool>| {
        use futures::SinkExt;
        let mut last = None;
        // Keep one BlueZ session: a new one every poll made BlueZ log an
        // "Adv Monitor app disconnected" and re-process its monitors each time.
        let mut session: Option<bluer::Session> = None;
        loop {
            if session.is_none() {
                session = bluer::Session::new().await.ok();
            }
            let on = match &session {
                Some(s) => match s.default_adapter().await {
                    Ok(adapter) => adapter.is_powered().await.unwrap_or(false),
                    Err(_) => false,
                },
                None => false,
            };
            if last != Some(on) {
                last = Some(on);
                if out.send(on).await.is_err() {
                    break;
                }
            }
            tokio::time::sleep(std::time::Duration::from_secs(3)).await;
        }
    })
}

/// Streams the shared status into the window. Waits for the Bluetooth side to
/// start, since the window can open first.
fn shared_status_stream() -> impl futures::Stream<Item = Message> {
    iced::stream::channel(8, async |mut out: futures::channel::mpsc::Sender<Message>| {
        use futures::SinkExt;
        let mut rx = loop {
            if let Some(rx) = crate::ipc::global_status() {
                break rx;
            }
            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        };
        loop {
            let status = rx.borrow_and_update().clone();
            if out.send(Message::SharedStatus(status)).await.is_err() || rx.changed().await.is_err() {
                break;
            }
        }
    })
}

/// Builds the window's AirPods state from the AACP manager, off the UI thread.
async fn airpods_snapshot(
    managers: Arc<RwLock<HashMap<String, DeviceManagers>>>,
    mac: String,
    device_name: String,
) -> Option<AirPodsState> {
    let aacp = managers.read().await.get(&mac).and_then(|m| m.get_aacp())?;
    let state = aacp.state.lock().await;
    let flag = |id: ControlCommandIdentifiers| {
        state
            .control_command_status_list
            .iter()
            .any(|s| s.identifier == id && matches!(s.value.as_slice(), [0x01]))
    };
    let allow_off = flag(ControlCommandIdentifiers::AllowOffOption);
    Some(AirPodsState {
        device_name,
        battery: state.battery_info.clone(),
        noise_control_mode: state
            .control_command_status_list
            .iter()
            .find_map(|s| {
                (s.identifier == ControlCommandIdentifiers::ListeningMode)
                    .then(|| s.value.first().map(AirPodsNoiseControlMode::from_byte))
                    .flatten()
            })
            .unwrap_or(AirPodsNoiseControlMode::Transparency),
        noise_control_state: noise_control_modes(allow_off),
        conversation_awareness_enabled: flag(ControlCommandIdentifiers::ConversationDetectConfig),
        personalized_volume_enabled: flag(ControlCommandIdentifiers::AdaptiveVolumeConfig),
        allow_off_mode: allow_off,
        ear_status: state.ear_detection_status.clone(),
        primary_bud: state.primary_bud,
        heart_rate: state.heart_rate_status,
        control_values: state.control_command_status_list.iter().map(|s| (s.identifier, s.value.clone())).collect(),
    })
}

fn parse_heart_rate_export_bound(
    input: &str,
    end_of_minute: bool,
    label: &str,
) -> Result<Option<i64>, String> {
    let input = input.trim();
    if input.is_empty() {
        return Ok(None);
    }
    crate::utils::parse_local_datetime_input(input, end_of_minute)
        .map(Some)
        .ok_or_else(|| format!("Invalid {label} time. Use YYYY-MM-DD HH:MM (local time)."))
}

/// Overwrites the keys in `update` inside `settings`, leaving other keys alone.
fn merge_settings(settings: &mut serde_json::Value, update: serde_json::Value) {
    if let (Some(target), serde_json::Value::Object(src)) = (settings.as_object_mut(), update) {
        target.extend(src);
    }
}

/// Saves a renamed device to devices.json so the new name survives restarts.
fn save_device_name(mac: &str, name: &str) {
    let path = get_devices_path();
    let Ok(json) = std::fs::read_to_string(&path) else { return };
    let Ok(mut devices) = serde_json::from_str::<HashMap<String, DeviceData>>(&json) else { return };
    if let Some(device) = devices.get_mut(mac) {
        device.name = name.to_string();
        if let Ok(updated) = serde_json::to_string(&devices)
            && let Err(e) = std::fs::write(&path, updated)
        {
            error!("Failed to save device name: {}", e);
        }
    }
}

async fn wait_for_message(ui_rx: Arc<Mutex<UnboundedReceiver<BluetoothUIMessage>>>) -> Message {
    let mut rx = ui_rx.lock().await;
    match rx.recv().await {
        Some(msg) => Message::BluetoothMessage(msg),
        None => {
            error!("UI message channel closed");
            Message::BluetoothMessage(BluetoothUIMessage::NoOp)
        }
    }
}

// async fn load_paired_devices() -> HashMap<String, Address> {
//     let mut devices = HashMap::new();
//
//     let session = Session::new().await.ok().unwrap();
//     let adapter = session.default_adapter().await.ok().unwrap();
//     let addresses = adapter.device_addresses().await.ok().unwrap();
//     for addr in addresses {
//         let device = adapter.device(addr).ok().unwrap();
//         let paired = device.is_paired().await.ok().unwrap();
//         if paired {
//             let name = device
//                 .name()
//                 .await
//                 .ok()
//                 .flatten()
//                 .unwrap_or_else(|| "Unknown".to_string());
//             devices.insert(name, addr);
//         }
//     }
//
//     devices
// }

#[cfg(test)]
mod tests {
    use super::{merge_settings, parse_heart_rate_export_bound};
    use serde_json::json;

    #[test]
    fn merging_settings_keeps_unknown_keys() {
        let mut settings = json!({"theme": "Dark", "future_option": 42});
        merge_settings(&mut settings, json!({"theme": "System", "stem_control": true}));
        assert_eq!(settings, json!({"theme": "System", "stem_control": true, "future_option": 42}));
    }

    #[test]
    fn export_bounds_accept_blank_valid_and_reject_invalid() {
        assert_eq!(parse_heart_rate_export_bound("", false, "From").unwrap(), None);
        let from = parse_heart_rate_export_bound("2026-12-16 08:05", false, "From")
            .unwrap()
            .unwrap();
        let to = parse_heart_rate_export_bound("2026-12-16 08:05", true, "To")
            .unwrap()
            .unwrap();
        assert_eq!(to - from, 59_999);
        assert!(parse_heart_rate_export_bound("16/12/2026", false, "From").is_err());
    }
}
