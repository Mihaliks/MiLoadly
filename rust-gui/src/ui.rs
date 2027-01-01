use crate::{
    backend::{self, Runtime, VERSION},
    i18n::{backend_text, tr, Lang, CHOICES},
    model::{self, Device, Limits, Release, Settings, Status, WatchedApp},
};
use eframe::egui::{
    self, Align, Align2, Button, Color32, CornerRadius, FontFamily, FontId, Frame, Id, Layout,
    Margin, RichText, Sense, Stroke, TextureHandle, Vec2,
};
use std::{
    collections::{HashMap, HashSet},
    ffi::OsString,
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, Sender},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

#[derive(Clone, Copy)]
struct Palette {
    bg: Color32,
    card: Color32,
    border: Color32,
    title: Color32,
    soft: Color32,
    accent: Color32,
    good: Color32,
    warn: Color32,
    bad: Color32,
    muted: Color32,
}
impl Palette {
    fn new(dark: bool) -> Self {
        if dark {
            Self {
                bg: Color32::from_rgb(19, 21, 25),
                card: Color32::from_rgb(28, 31, 37),
                border: Color32::from_rgb(43, 48, 57),
                title: Color32::from_rgb(242, 244, 249),
                soft: Color32::from_rgb(158, 167, 182),
                accent: Color32::from_rgb(78, 137, 246),
                good: Color32::from_rgb(89, 210, 149),
                warn: Color32::from_rgb(245, 182, 89),
                bad: Color32::from_rgb(255, 118, 123),
                muted: Color32::from_rgb(40, 45, 54),
            }
        } else {
            Self {
                bg: Color32::from_rgb(244, 246, 249),
                card: Color32::WHITE,
                border: Color32::from_rgb(225, 229, 236),
                title: Color32::from_rgb(22, 30, 43),
                soft: Color32::from_rgb(100, 111, 128),
                accent: Color32::from_rgb(43, 105, 228),
                good: Color32::from_rgb(26, 144, 83),
                warn: Color32::from_rgb(178, 108, 26),
                bad: Color32::from_rgb(195, 52, 61),
                muted: Color32::from_rgb(236, 239, 245),
            }
        }
    }
}

#[derive(Debug)]
enum Event {
    Status(Result<Status, String>),
    Action {
        result: Result<String, String>,
        status: Result<Status, String>,
    },
    Pick(Option<Vec<PathBuf>>),
    PickFolder(Option<PathBuf>),
    Settings {
        result: Result<Settings, String>,
        status: Result<Status, String>,
    },
    Login(Result<(), String>),
    Folder(Result<(), String>),
    UpdateCheck(Result<Option<Release>, String>),
    UpdateApply(Result<(), String>),
}

pub struct MiLoadly {
    runtime: Runtime,
    fixture: bool,
    ru: Lang,
    settings: Settings,
    settings_modal: bool,
    dark: bool,
    status: Option<Status>,
    selected: HashSet<String>,
    known_apps: HashSet<String>,
    selected_device: Option<String>,
    busy: Option<String>,
    tx: Sender<Event>,
    rx: Receiver<Event>,
    message: Option<(String, bool)>,
    last_refresh: Instant,
    update_offer: Option<Release>,
    update_modal: bool,
    updating: bool,
    update_failed: bool,
    update_error: Option<String>,
    install_confirm: bool,
    logout_confirm: bool,
    mi_login: String,
    mi_password: String,
    icons: HashMap<String, Option<TextureHandle>>,
    pending_drop: Vec<PathBuf>,
}

fn style(ctx: &egui::Context, dark: bool) {
    let p = Palette::new(dark);
    let mut s = (*ctx.style()).clone();
    s.visuals = if dark {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };
    s.visuals.panel_fill = p.bg;
    s.visuals.window_fill = p.card;
    s.visuals.override_text_color = Some(p.title);
    s.visuals.extreme_bg_color = p.muted;
    s.visuals.faint_bg_color = p.muted;
    s.visuals.selection.bg_fill = p.accent.gamma_multiply(0.25);
    s.visuals.selection.stroke = Stroke::new(1.0_f32, p.accent);
    s.visuals.widgets.inactive.bg_fill = p.card;
    s.visuals.widgets.inactive.weak_bg_fill = p.card;
    s.visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, p.border);
    s.visuals.widgets.hovered.bg_fill = p.muted;
    s.visuals.widgets.hovered.weak_bg_fill = p.muted;
    s.visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, p.accent);
    s.visuals.widgets.active.bg_fill = p.accent.gamma_multiply(0.18);
    s.visuals.widgets.active.weak_bg_fill = p.accent.gamma_multiply(0.18);
    s.visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, p.accent);
    s.visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, p.border);
    s.visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, p.soft);
    for w in [
        &mut s.visuals.widgets.inactive,
        &mut s.visuals.widgets.hovered,
        &mut s.visuals.widgets.active,
    ] {
        w.corner_radius = CornerRadius::same(7);
    }
    s.spacing.item_spacing = egui::vec2(7.0, 4.0);
    s.spacing.button_padding = egui::vec2(9.0, 4.0);
    s.spacing.interact_size = egui::vec2(26.0, 26.0);
    s.text_styles.insert(
        egui::TextStyle::Body,
        FontId::new(13.0, FontFamily::Proportional),
    );
    s.text_styles.insert(
        egui::TextStyle::Button,
        FontId::new(12.5, FontFamily::Proportional),
    );
    s.text_styles.insert(
        egui::TextStyle::Small,
        FontId::new(11.5, FontFamily::Proportional),
    );
    ctx.set_style(s);
}

impl MiLoadly {
    pub fn new(ctx: &egui::Context, runtime: Runtime, fixture: Option<Status>) -> Self {
        let (tx, rx) = mpsc::channel();
        let dark = ctx.style().visuals.dark_mode;
        style(ctx, dark);
        let mut app = Self {
            runtime,
            fixture: fixture.is_some(),
            ru: Lang::preferred("system"),
            settings: Settings::default(),
            settings_modal: false,
            dark,
            status: None,
            selected: HashSet::new(),
            known_apps: HashSet::new(),
            selected_device: None,
            busy: None,
            tx,
            rx,
            message: None,
            last_refresh: Instant::now(),
            update_offer: None,
            update_modal: false,
            updating: false,
            update_failed: false,
            update_error: None,
            install_confirm: false,
            logout_confirm: false,
            mi_login: String::new(),
            mi_password: String::new(),
            icons: HashMap::new(),
            pending_drop: Vec::new(),
        };
        if let Some(data) = fixture {
            app.apply_status(data);
        } else {
            app.refresh(ctx, false, true);
            let runtime = app.runtime.clone();
            let tx = app.tx.clone();
            let ctx = ctx.clone();
            // Network errors are expected offline: the main interface remains available.
            if runtime.can_update() {
                thread::spawn(move || {
                    let _ = tx.send(Event::UpdateCheck(runtime.check_update()));
                    ctx.request_repaint();
                });
            }
        }
        app
    }

    fn p(&self) -> Palette {
        Palette::new(self.dark)
    }
    fn t(&self, en: &'static str, ru: &'static str) -> &'static str {
        tr(self.ru, en, ru)
    }
    fn idle(&self) -> bool {
        self.busy.is_none() && !self.updating && !self.fixture
    }

    fn apply_status(&mut self, data: Status) {
        let current: HashSet<_> = data.apps.iter().map(|app| app.bundle_id.clone()).collect();
        self.selected.retain(|id| current.contains(id));
        for app in &data.apps {
            if !self.known_apps.contains(&app.bundle_id)
                && matches!(app.status.as_str(), "ready" | "update")
            {
                self.selected.insert(app.bundle_id.clone());
            }
        }
        self.known_apps = current;
        if self
            .selected_device
            .as_ref()
            .is_some_and(|id| !data.devices.iter().any(|d| d.udid == *id))
        {
            self.selected_device = None;
        }
        if self.selected_device.is_none() {
            self.selected_device = model::default_device(&data);
        }
        if let Some(settings) = data.settings.clone() {
            self.apply_settings(settings);
        } else if self.settings.apps_dir.is_empty() {
            self.settings.apps_dir = data.apps_dir.clone();
        }
        self.status = Some(data);
        self.last_refresh = Instant::now();
    }

    fn refresh(&mut self, ctx: &egui::Context, force: bool, startup: bool) {
        if self.fixture || self.busy.is_some() || self.updating {
            return;
        }
        self.busy = Some(
            self.t(
                if startup {
                    "Connecting…"
                } else {
                    "Refreshing…"
                },
                if startup {
                    "Подключение…"
                } else {
                    "Обновление…"
                },
            )
            .into(),
        );
        let runtime = self.runtime.clone();
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        thread::spawn(move || {
            let _ = tx.send(Event::Status(runtime.status(force)));
            ctx.request_repaint();
        });
    }

    fn action(&mut self, ctx: &egui::Context, args: Vec<OsString>, label: String) {
        if !self.idle() {
            return;
        }
        self.busy = Some(label);
        self.message = None;
        let runtime = self.runtime.clone();
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        thread::spawn(move || {
            let result = runtime.command(&args);
            let status = runtime.status(false);
            let _ = tx.send(Event::Action { result, status });
            ctx.request_repaint();
        });
    }

    fn apply_settings(&mut self, settings: Settings) {
        self.ru = Lang::preferred(&settings.language);
        self.settings = settings;
    }

    fn change_settings(&mut self, ctx: &egui::Context, options: Vec<OsString>) {
        if !self.idle() {
            return;
        }
        self.busy = Some(self.t("Saving settings…", "Сохраняю настройки…").into());
        self.message = None;
        let runtime = self.runtime.clone();
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        thread::spawn(move || {
            let mut args = backend::words(&["settings"]);
            args.extend(options);
            let result = runtime.command(&args).and_then(|_| {
                let output = runtime.command(&backend::words(&["settings", "--json"]))?;
                serde_json::from_str::<Settings>(&output)
                    .map_err(|e| format!("Invalid settings: {e}"))
            });
            let status = runtime.status(false);
            let _ = tx.send(Event::Settings { result, status });
            ctx.request_repaint();
        });
    }

    fn pick_apps_folder(&mut self, ctx: &egui::Context) {
        if !self.idle() {
            return;
        }
        self.busy = Some(self.t("Choosing folder…", "Выбор папки…").into());
        let initial_dir = PathBuf::from(&self.settings.apps_dir);
        let title = self.t("Select watched IPA folder", "Выбрать папку с IPA");
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        thread::spawn(move || {
            let mut dialog = rfd::FileDialog::new().set_title(title);
            if initial_dir.is_absolute() && initial_dir.is_dir() {
                dialog = dialog.set_directory(initial_dir);
            }
            let _ = tx.send(Event::PickFolder(dialog.pick_folder()));
            ctx.request_repaint();
        });
    }

    fn pick(&mut self, ctx: &egui::Context) {
        if !self.idle() {
            return;
        }
        self.busy = Some(self.t("Choosing files…", "Выбор файлов…").into());
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        let title = self.t("Add IPA files", "Добавить IPA-файлы");
        thread::spawn(move || {
            let paths = rfd::FileDialog::new()
                .set_title(title)
                .add_filter("iOS Application Archive", &["ipa"])
                .pick_files();
            let _ = tx.send(Event::Pick(paths));
            ctx.request_repaint();
        });
    }

    fn import(&mut self, ctx: &egui::Context, paths: Vec<PathBuf>) {
        let files = backend::ipa_paths(paths);
        if files.is_empty() {
            self.message = Some((
                self.t(
                    "Choose at least one .ipa file.",
                    "Выбери хотя бы один .ipa-файл.",
                )
                .into(),
                true,
            ));
            return;
        }
        if !self.idle() {
            if !self.fixture {
                self.pending_drop.extend(files);
            }
            return;
        }
        let mut args = backend::words(&["add"]);
        args.extend(files.into_iter().map(PathBuf::into_os_string));
        self.action(ctx, args, self.t("Importing IPA…", "Импорт IPA…").into());
    }

    fn login(&mut self, ctx: &egui::Context) {
        if !self.idle() {
            return;
        }
        self.busy = Some(self.t("Opening login…", "Открываю вход…").into());
        let runtime = self.runtime.clone();
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        thread::spawn(move || {
            let _ = tx.send(Event::Login(backend::launch_login(&runtime)));
            ctx.request_repaint();
        });
    }

    fn mi_login(&mut self, ctx: &egui::Context, login: String, password: String) {
        if !self.idle() || login.trim().is_empty() || password.is_empty() {
            return;
        }
        self.busy = Some(self.t("Signing in…", "Вход…").into());
        self.message = None;
        let runtime = self.runtime.clone();
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        thread::spawn(move || {
            let result = runtime.mi_login(&login, &password).map(|_| String::new());
            let status = runtime.status(false);
            let _ = tx.send(Event::Action { result, status });
            ctx.request_repaint();
        });
    }

    fn mi_logout(&mut self, ctx: &egui::Context) {
        if !self.idle() {
            return;
        }
        self.busy = Some(self.t("Signing out…", "Выход…").into());
        self.message = None;
        let runtime = self.runtime.clone();
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        thread::spawn(move || {
            let result = runtime.mi_logout().map(|_| String::new());
            let status = runtime.status(false);
            let _ = tx.send(Event::Action { result, status });
            ctx.request_repaint();
        });
    }

    fn reveal(&mut self, ctx: &egui::Context) {
        if !self.idle() {
            return;
        }
        let path = self
            .status
            .as_ref()
            .map(|s| PathBuf::from(&s.apps_dir))
            .unwrap_or_default();
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        thread::spawn(move || {
            let _ = tx.send(Event::Folder(backend::reveal_folder(&path)));
            ctx.request_repaint();
        });
    }

    fn mandatory_update(&self) -> Option<&Release> {
        self.update_offer
            .as_ref()
            .filter(|release| release.mandatory)
    }

    fn dismiss_update(&mut self) {
        // A required update can only be installed or exited, never dismissed.
        if self.mandatory_update().is_none() {
            self.update_modal = false;
        }
    }

    fn start_update(&mut self, ctx: &egui::Context, release: Release) {
        if self.fixture || !self.idle() {
            return;
        }
        self.updating = true;
        self.update_modal = false;
        self.update_failed = false;
        self.update_error = None;
        self.message = None;
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        let runtime = self.runtime.clone();
        thread::spawn(move || {
            let _ = tx.send(Event::UpdateApply(runtime.apply_update(&release)));
            ctx.request_repaint();
        });
    }

    fn drain_events(&mut self, ctx: &egui::Context) {
        while let Ok(event) = self.rx.try_recv() {
            match event {
                Event::Status(data) => {
                    self.busy = None;
                    self.last_refresh = Instant::now();
                    match data {
                        Ok(status) => self.apply_status(status),
                        Err(error) => self.message = Some((error, true)),
                    }
                }
                Event::Action { result, status } => {
                    self.busy = None;
                    self.last_refresh = Instant::now();
                    match result {
                        Ok(output) if !output.trim().is_empty() => {
                            self.message = Some((output.chars().take(1200).collect(), false))
                        }
                        Ok(_) => self.message = None,
                        Err(error) => self.message = Some((error, true)),
                    }
                    match status {
                        Ok(status) => self.apply_status(status),
                        Err(error) => {
                            if self.message.is_none() {
                                self.message = Some((error, true));
                            }
                        }
                    }
                }
                Event::Settings { result, status } => {
                    self.busy = None;
                    self.last_refresh = Instant::now();
                    let settings_ok = result.is_ok();
                    match result {
                        Ok(settings) => self.apply_settings(settings),
                        Err(error) => {
                            self.ru = Lang::preferred(&self.settings.language);
                            self.message = Some((error, true));
                        }
                    }
                    match status {
                        Ok(status) => self.apply_status(status),
                        Err(error) if settings_ok => self.message = Some((error, true)),
                        Err(_) => {}
                    }
                }
                Event::PickFolder(path) => {
                    self.busy = None;
                    if let Some(path) = path {
                        if path.is_absolute() {
                            let mut args = backend::words(&["--apps-dir"]);
                            args.push(path.into_os_string());
                            self.change_settings(ctx, args);
                        } else {
                            self.message = Some((
                                self.t(
                                    "Select an absolute folder path.",
                                    "Выбери абсолютный путь к папке.",
                                )
                                .into(),
                                true,
                            ));
                        }
                    }
                }
                Event::Pick(paths) => {
                    self.busy = None;
                    if let Some(paths) = paths {
                        self.import(ctx, paths);
                    }
                }
                Event::Login(result) => {
                    self.busy = None;
                    self.message = Some(match result { Ok(_) => (self.t("Complete Apple ID login in the Terminal. Status refreshes automatically.", "Заверши вход по Apple ID в терминале. Статус обновится автоматически.").into(), false), Err(e) => (e, true) });
                    self.last_refresh = Instant::now() - Duration::from_secs(8);
                }
                Event::Folder(result) => {
                    if let Err(error) = result {
                        self.message = Some((error, true));
                    }
                }
                Event::UpdateCheck(Ok(Some(release))) => {
                    self.update_offer = Some(release);
                    self.update_modal = true;
                    self.update_failed = false;
                    self.update_error = None;
                }
                // Offline checks never dismiss an already required update.
                Event::UpdateCheck(Ok(None) | Err(_)) => {}
                Event::UpdateApply(Ok(())) => {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
                Event::UpdateApply(Err(error)) => {
                    self.updating = false;
                    self.update_failed = true;
                    self.update_error = Some(error.clone());
                    self.message = Some((error, true));
                }
            }
        }
        if self.idle() && !self.pending_drop.is_empty() {
            let files = std::mem::take(&mut self.pending_drop);
            self.import(ctx, files);
        }
    }

    fn header(&mut self, ui: &mut egui::Ui) {
        let p = self.p();
        ui.horizontal(|ui| {
            ui.label(RichText::new("MiLoadly").size(20.0).strong().color(p.title));
            ui.label(
                RichText::new(format!("v{VERSION}"))
                    .size(10.5)
                    .color(p.soft),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .button(self.t("⚙ Settings", "⚙ Настройки"))
                    .on_hover_text(self.t(
                        "Language, renewal, IPA folder",
                        "Язык, продление, папка IPA",
                    ))
                    .clicked()
                {
                    self.settings_modal = true;
                }
                if ui
                    .add_enabled(
                        self.idle(),
                        Button::new(self.t("↻  Refresh", "↻  Обновить")),
                    )
                    .clicked()
                {
                    self.refresh(ui.ctx(), true, false);
                }
                if let Some(release) = self.update_offer.as_ref() {
                    let label = format!("{} {}", self.t("Update", "Версия"), release.version);
                    if ui.add_enabled(!self.updating, primary(label, p)).clicked() {
                        self.update_modal = true;
                    }
                }
            });
        });
        ui.add_space(2.0);
        ui.horizontal_wrapped(|ui| {
            let mut renew = self.status.as_ref().is_some_and(|s| s.auto_renew);
            let mut update = self.status.as_ref().and_then(|s| s.auto_update).unwrap_or(false);
            ui.add_enabled_ui(self.idle() && self.status.is_some(), |ui| {
                if switch(ui, &mut renew, self.t("Auto-renew", "Автопродление"), p).changed() {
                    self.action(ui.ctx(), backend::words(&["auto-renew", if renew { "on" } else { "off" }]), self.t("Saving settings…", "Сохраняю настройки…").into());
                }
            });
            info(ui, "renew-help", self.t("Auto-renew", "Автопродление"), self.t("Renew the signatures of installed apps automatically when the device is reachable. The background agent must be running; Apple’s signing limits still apply.", "Автоматически продлевает подписи установленных приложений, если устройство доступно. Нужен запущенный фоновый агент; лимиты Apple продолжают действовать."), p);
            ui.separator();
            ui.add_enabled_ui(self.idle() && self.status.is_some(), |ui| {
                if switch(ui, &mut update, self.t("Auto-update", "Автообновление"), p).changed() {
                    self.action(ui.ctx(), backend::words(&["auto-update", if update { "on" } else { "off" }]), self.t("Saving settings…", "Сохраняю настройки…").into());
                }
            });
            info(ui, "update-help", self.t("Auto-update", "Автообновление"), self.t("Auto-update means auto-installation: when a newer IPA is added to the watched folder or imported with Add IPA, it replaces the previous queued version of that app and may be installed automatically onto reachable devices where it is already installed. New apps still require approval.", "Автообновление — это автоустановка: когда в папке появится более новая версия IPA или она будет импортирована через «+ Добавить IPA», она заменит прежнюю версию в очереди и может автоматически установиться на доступные устройства, где приложение уже установлено. Новые приложения требуют подтверждения."), p);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if self.updating { ui.spinner(); ui.label(RichText::new(self.t("Preparing update…", "Загрузка обновления…")).size(12.0).color(p.soft)); }
                else if let Some(label) = &self.busy { ui.spinner(); ui.label(RichText::new(label).size(12.0).color(p.soft)); }

            });
        });
    }

    fn limits(&mut self, ui: &mut egui::Ui, status: &Status) {
        let p = self.p();
        let limits = status.limits.as_ref();
        ui.horizontal(|ui| {
            section(ui, self.t("Account limits", "Лимиты аккаунта"), p);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if let Some(l) = limits {
                    if l.fetched_at > 0.0 {
                        ui.label(
                            RichText::new(age(l.fetched_at, self.ru))
                                .size(11.0)
                                .color(p.soft),
                        )
                        .on_hover_text(self.t("Last refresh", "Последнее обновление"));
                    }
                    pill(
                        ui,
                        if l.is_free {
                            "Personal Team"
                        } else {
                            "Developer Program"
                        },
                        p.accent,
                        p.muted,
                    );
                } else {
                    ui.label(
                        RichText::new(if status.login_needed {
                            self.t("Sign in to see limits", "Войди, чтобы увидеть лимиты")
                        } else {
                            self.t("Unavailable · refresh", "Недоступно · обнови")
                        })
                        .size(11.5)
                        .color(p.soft),
                    );
                }
            });
        });
        let ru = self.ru;
        let items = [
            ("certificates", tr(ru,"Certificates", "Сертификаты"), limits.map(|l| &l.certificates), tr(ru,"Signing credentials issued to your Apple team. They are used to sign apps; revoking a certificate can invalidate apps signed with it. This is separate from phones and bundle IDs.", "Ключи подписи, выпущенные для команды Apple. Они подписывают приложения; отзыв сертификата может нарушить работу подписанных им приложений. Это не число устройств и не число App ID.")),
            ("devices", tr(ru,"Devices", "Устройства"), limits.map(|l| &l.devices), tr(ru,"Physical iPhones and iPads registered to your Apple team for signing. Registration consumes a device slot, even if the device has several apps. This is not the number of simultaneous installed apps.", "iPhone и iPad, зарегистрированные в команде Apple для подписи. Регистрация занимает слот устройства, независимо от количества приложений на нём. Это не число одновременно установленных приложений.")),
            ("app_ids", tr(ru,"App IDs", "App ID"), limits.map(|l| &l.app_ids), tr(ru,"Distinct application identifiers (bundle IDs) registered with Apple for signing. Different app IDs use separate slots; app extensions may also use IDs. Reinstalling an existing identifier is generally not a new registration.", "Уникальные идентификаторы приложений (Bundle ID), зарегистрированные в Apple для подписи. Разные идентификаторы занимают отдельные слоты; расширения приложений тоже могут их использовать. Переустановка того же идентификатора обычно не требует нового слота.")),
        ];
        ui.columns(3, |columns| {
            for (col, (id, name, quota, description)) in columns.iter_mut().zip(items) {
                card(p).show(col, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(name).size(12.0).color(p.soft).strong());
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            info(ui, id, name, description, p);
                        });
                    });
                    let (value, fraction, tint) = match quota {
                        Some(q) if q.limit > 0 => (
                            format!("{}/{}", q.active, q.limit),
                            Some((q.active as f32 / q.limit as f32).clamp(0.0, 1.0)),
                            if q.free == 0 { p.warn } else { p.good },
                        ),
                        Some(q) => (q.active.to_string(), None, p.title),
                        None => ("—".to_owned(), None, p.soft),
                    };
                    let subtitle = quota
                        .map(|q| {
                            if q.limit > 0 {
                                format!("{} {}", q.free, tr(ru, "free", "своб."))
                            } else {
                                tr(ru, "Limit not reported", "Лимит не указан").into()
                            }
                        })
                        .unwrap_or_else(|| tr(ru, "No data", "Нет данных").into());
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(value).size(22.0).strong().color(p.title));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(RichText::new(subtitle).size(11.0).color(tint));
                        });
                    });
                    progress(ui, fraction, tint, p);
                });
            }
        });
        if let Some(l) = limits {
            egui::CollapsingHeader::new(
                RichText::new(self.t("Quota details", "Подробности лимитов"))
                    .size(11.5)
                    .color(p.soft),
            )
            .id_salt("quota-details")
            .show(ui, |ui| quota_details(ui, l, self.ru, p));
            if let Some(error) = l.error.as_ref().filter(|s| !s.is_empty()) {
                ui.label(
                    RichText::new(backend_text(self.ru, error))
                        .size(11.5)
                        .color(p.warn),
                );
            }
        }
    }

    fn accounts(&mut self, ui: &mut egui::Ui, status: &Status) {
        let p = self.p();
        ui.horizontal(|ui| {
            section(ui, self.t("Apple ID accounts", "Аккаунты Apple ID"), p);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .add_enabled(self.idle(), Button::new(self.t("+ Sign in", "+ Войти")))
                    .clicked()
                {
                    self.login(ui.ctx());
                }
                if status.selected_account.is_some()
                    && ui
                        .add_enabled(self.idle(), Button::new(self.t("Sign out", "Выйти")))
                        .clicked()
                {
                    self.logout_confirm = true;
                }
            });
        });
        if status.accounts.is_empty() {
            card(p).show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.label(RichText::new(self.t("No account connected", "Аккаунт не подключён")).strong());
                ui.label(RichText::new(self.t("Apple ID login opens a secure terminal prompt. MiLoadly does not ask for your password inside the GUI.", "Вход открывает защищённый запрос в терминале. MiLoadly не запрашивает пароль в интерфейсе.")).size(12.0).color(p.soft));
            });
        } else {
            card(p).show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                for (i, account) in status.accounts.iter().enumerate() {
                    if i > 0 {
                        ui.separator();
                    }
                    ui.horizontal(|ui| {
                        let selected = account.selected
                            || status.selected_account.as_deref() == Some(account.email.as_str());
                        ui.label(
                            RichText::new(if selected { "●" } else { "○" })
                                .color(if selected { p.good } else { p.soft })
                                .size(16.0),
                        );
                        let width = (ui.available_width() - 90.0).max(85.0);
                        ui.allocate_ui_with_layout(
                            egui::vec2(width, 25.0),
                            Layout::left_to_right(Align::Center),
                            |ui| {
                                let team_width = if account.team.is_empty() {
                                    0.0
                                } else {
                                    132.0_f32.min(width * 0.35)
                                };
                                let email_width = (width - team_width).max(60.0);
                                ui.add_sized(
                                    [email_width, 22.0],
                                    egui::Label::new(
                                        RichText::new(&account.email).strong().size(13.0),
                                    )
                                    .truncate(),
                                )
                                .on_hover_text(&account.email);
                                if team_width > 0.0 {
                                    ui.add_sized(
                                        [team_width - 7.0, 20.0],
                                        egui::Label::new(
                                            RichText::new(&account.team).size(11.0).color(p.soft),
                                        )
                                        .truncate(),
                                    )
                                    .on_hover_text(&account.team);
                                }
                            },
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if selected {
                                pill(ui, self.t("Selected", "Выбран"), p.good, p.muted);
                            } else if ui
                                .add_enabled(self.idle(), Button::new(self.t("Select", "Выбрать")))
                                .clicked()
                            {
                                self.action(
                                    ui.ctx(),
                                    backend::words(&["switch", &account.email]),
                                    self.t("Switching account…", "Переключение аккаунта…")
                                        .into(),
                                );
                            }
                        });
                    });
                }
            });
        }
    }

    fn queue(&mut self, ui: &mut egui::Ui, status: &Status) {
        let p = self.p();
        let ru = self.ru;
        ui.horizontal(|ui| {
            section(ui, self.t("IPA library", "Библиотека IPA"), p);
            ui.label(
                RichText::new(status.apps.len().to_string())
                    .color(p.soft)
                    .size(12.0),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .add_enabled(
                        self.idle(),
                        primary(self.t("+ Add IPA", "+ Добавить IPA"), p),
                    )
                    .clicked()
                {
                    self.pick(ui.ctx());
                }
                if ui
                    .add_enabled(
                        self.idle() && !status.apps_dir.is_empty(),
                        Button::new(self.t("Open folder", "Открыть папку")),
                    )
                    .on_hover_text(&status.apps_dir)
                    .clicked()
                {
                    self.reveal(ui.ctx());
                }
            });
        });
        if status.apps.is_empty() {
            card(p).show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(RichText::new("↓").size(24.0).color(p.accent));
                    let width = (ui.available_width() - 112.0).max(100.0);
                    ui.allocate_ui_with_layout(
                        egui::vec2(width, 31.0),
                        Layout::top_down(Align::Min),
                        |ui| {
                            ui.set_max_width(width);
                            ui.spacing_mut().item_spacing.y = 1.5;
                            ui.label(
                                RichText::new(
                                    self.t("Drop IPA files here", "Перетащи IPA-файлы сюда"),
                                )
                                .strong()
                                .size(13.0),
                            );
                            ui.label(
                                RichText::new(self.t(
                                    "Import multiple apps at once.",
                                    "Можно импортировать сразу несколько приложений.",
                                ))
                                .size(11.5)
                                .color(p.soft),
                            );
                        },
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .add_enabled(
                                self.idle(),
                                Button::new(self.t("Browse files", "Выбрать файлы")),
                            )
                            .clicked()
                        {
                            self.pick(ui.ctx());
                        }
                    });
                });
            });
            return;
        }
        card(p).show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                let mut all = self.selected.len() == status.apps.len();
                if ui
                    .add_enabled(
                        self.idle(),
                        egui::Checkbox::new(&mut all, self.t("Select all", "Выбрать все")),
                    )
                    .changed()
                {
                    if all {
                        self.selected = status.apps.iter().map(|a| a.bundle_id.clone()).collect();
                    } else {
                        self.selected.clear();
                    }
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!(
                            "{} {}",
                            self.selected.len(),
                            self.t("selected", "выбрано")
                        ))
                        .size(11.5)
                        .color(p.soft),
                    );
                });
            });
            for app in &status.apps {
                ui.separator();
                self.queue_row(ui, app, status);
            }
            ui.separator();
            ui.add_space(1.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(self.t("Target device", "Устройство"))
                        .size(12.0)
                        .color(p.soft),
                );
                let label = self
                    .selected_device
                    .as_ref()
                    .and_then(|id| status.devices.iter().find(|d| d.udid == *id))
                    .map(|d| device_label(d, status, ru))
                    .unwrap_or_else(|| self.t("Choose iPhone or iPad", "Выбери iPhone или iPad").to_owned());
                ui.add_enabled_ui(self.idle(), |ui| {
                    egui::ComboBox::from_id_salt("target-device")
                        .selected_text(label)
                        .width(200.0)
                        .show_ui(ui, |ui| {
                            for d in &status.devices {
                                ui.selectable_value(
                                    &mut self.selected_device,
                                    Some(d.udid.clone()),
                                    device_label(d, status, ru),
                                );
                            }
                        });
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let enabled = self.idle()
                        && !self.selected.is_empty()
                        && self.selected_device.is_some()
                        && !status.accounts.is_empty();
                    if ui
                        .add_enabled(
                            enabled,
                            primary(
                                format!(
                                    "{} {}",
                                    self.t("Install", "Установить"),
                                    self.selected.len()
                                ),
                                p,
                            ),
                        )
                        .clicked()
                    {
                        self.install_confirm = true;
                    }
                });
            });
            if let Some(device) = status
                .devices
                .iter()
                .find(|d| Some(&d.udid) == self.selected_device.as_ref())
            {
                if let Some(check) = &device.preflight {
                    ui.horizontal_wrapped(|ui| {
                        if check.trusted {
                            ui.colored_label(
                                p.good,
                                self.t("Device access verified", "Доступ подтверждён"),
                            );
                        }
                        if check.free {
                            if let Some(slots) = check.slots {
                                ui.label(format!("{} {slots}", self.t("Free slots", "Мест")));
                            }
                            if let Some(ids) = check.ids {
                                ui.label(format!("App ID {ids}"));
                            }
                            ui.label(self.t("Signature up to 7 days", "Подпись до 7 дней"));
                        }
                        if ui
                            .add_enabled(
                                self.idle(),
                                Button::new(self.t("Check again", "Проверить заново")),
                            )
                            .clicked()
                        {
                            self.refresh(ui.ctx(), true, false);
                        }
                    });
                    let need = self
                        .selected
                        .iter()
                        .filter(|id| !device.apps.iter().any(|a| &a.bundle_id == *id))
                        .count();
                    let capacity = check.slots.is_some_and(|slots| need > slots);
                    for hint in check
                        .hints
                        .iter()
                        .map(String::as_str)
                        .chain(capacity.then_some("capacity"))
                    {
                        let text = match hint {
                            "connect" => self.t("Connect iPhone via USB", "Подключи iPhone по USB"),
                            "trust" => self.t(
                                "Unlock iPhone and tap Trust",
                                "Разблокируй iPhone и нажми «Доверять»",
                            ),
                            "developer" => self.t(
                                "Enable Developer Mode in iPhone settings",
                                "Включи режим разработчика в настройках iPhone",
                            ),
                            "login" => {
                                self.t("Add an Apple ID for signing", "Добавь Apple ID для подписи")
                            }
                            "refresh" => self.t("Refresh Apple limits", "Обнови лимиты Apple"),
                            "ids" => self.t(
                                "No new App IDs. Wait for the limit to reset",
                                "Нет новых App ID. Дождись сброса лимита",
                            ),
                            "capacity" => self.t(
                                "Free a slot or select fewer new apps",
                                "Освободи место или выбери меньше новых приложений",
                            ),
                            _ => continue,
                        };
                        ui.colored_label(p.warn, text);
                    }
                }
            }
            if status.devices.is_empty() {
                ui.label(
                    RichText::new(self.t(
                        "Connect and trust a device before approving installation.",
                        "Подключи устройство и подтверди доверие перед установкой.",
                    ))
                    .size(11.5)
                    .color(p.soft),
                );
            }
        });
    }

    fn queue_row(&mut self, ui: &mut egui::Ui, app: &WatchedApp, status: &Status) {
        let p = self.p();
        ui.horizontal(|ui| {
            let mut selected = self.selected.contains(&app.bundle_id);
            if ui
                .add_enabled(self.idle(), egui::Checkbox::without_text(&mut selected))
                .changed()
            {
                if selected {
                    self.selected.insert(app.bundle_id.clone());
                } else {
                    self.selected.remove(&app.bundle_id);
                }
            }
            self.app_icon(ui, app.icon.as_deref(), &app.name, 29.0);
            let preferred = self
                .selected_device
                .as_ref()
                .and_then(|id| app.installed.iter().find(|i| i.udid == *id));
            let state = match (self.selected_device.as_ref(), preferred) {
                (Some(_), None) => "ready",
                (Some(_), Some(i)) if i.version == app.version && i.build == app.build => {
                    "installed"
                }
                (Some(_), Some(_)) => "update",
                _ => app.status.as_str(),
            };
            let width = (ui.available_width() - if app.pending.is_some() { 230.0 } else { 110.0 })
                .max(90.0);
            ui.allocate_ui_with_layout(
                egui::vec2(width, 29.0),
                Layout::top_down(Align::Min),
                |ui| {
                    ui.set_max_width(width);
                    ui.spacing_mut().item_spacing.y = 1.0;
                    ui.add(
                        egui::Label::new(RichText::new(&app.name).strong().size(13.0)).truncate(),
                    )
                    .on_hover_text(&app.name);
                    ui.add(
                        egui::Label::new(
                            RichText::new(format!("{} · {}", app.version, app.bundle_id))
                                .size(11.5)
                                .color(p.soft),
                        )
                        .truncate(),
                    );
                },
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if let Some(pending) = &app.pending {
                    let relevant = pending
                        .device
                        .as_ref()
                        .is_none_or(|id| self.selected_device.as_ref() == Some(id));
                    if relevant {
                        match pending.status.as_str() {
                            "waiting" | "approved" => {
                                if ui
                                    .add_enabled(
                                        self.idle(),
                                        Button::new(self.t("Dismiss", "Отложить")),
                                    )
                                    .on_hover_text(backend_text(self.ru, &pending.reason))
                                    .clicked()
                                {
                                    self.action(
                                        ui.ctx(),
                                        backend::words(&["dismiss", &app.bundle_id]),
                                        self.t("Updating queue…", "Обновление очереди…").into(),
                                    );
                                }
                            }
                            _ => {}
                        }
                    }
                }
                let stale = self
                    .selected_device
                    .as_ref()
                    .and_then(|id| status.devices.iter().find(|d| d.udid == *id))
                    .is_some_and(|d| !d.online || d.verified == Some(false));
                let (label, color) = match state {
                    "installed" if stale => (self.t("Last installed", "Было установлено"), p.warn),
                    "installed" => (self.t("Installed", "Установлено"), p.good),
                    "update" => (self.t("Update", "Обновление"), p.accent),
                    _ => (self.t("Ready", "Готово"), p.soft),
                };
                pill(ui, label, color, p.muted);
                if let Some(pending) = &app.pending {
                    if pending.status == "approved" {
                        let target = pending
                            .device
                            .as_ref()
                            .and_then(|id| status.devices.iter().find(|d| d.udid == *id))
                            .map(|d| d.name.as_str());
                        let label = if let Some(name) = target {
                            format!("{} · {name}", self.t("Queued", "В очереди"))
                        } else {
                            self.t("Queued", "В очереди").to_owned()
                        };
                        ui.label(RichText::new(label).size(10.5).color(p.accent));
                    }
                }
            });
        });
    }

    fn devices(&mut self, ui: &mut egui::Ui, status: &Status) {
        let p = self.p();
        ui.horizontal(|ui| {
            section(
                ui,
                self.t("Devices & signatures", "Устройства и подписи"),
                p,
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let has_app = status
                    .devices
                    .iter()
                    .any(|d| d.online && d.apps.iter().any(|a| a.managed.unwrap_or(false)));
                if ui
                    .add_enabled(
                        self.idle() && has_app && !status.accounts.is_empty(),
                        Button::new(self.t("Renew now", "Продлить сейчас")),
                    )
                    .clicked()
                {
                    self.action(
                        ui.ctx(),
                        backend::words(&["renew"]),
                        self.t("Renewing signatures…", "Продление подписей…").into(),
                    );
                }
            });
        });
        if status.devices.is_empty() {
            card(p).show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.label(RichText::new(self.t("No devices found", "Устройства не найдены")).strong());
                ui.label(RichText::new(self.t("Connect via USB or Wi-Fi. Unlock the device and trust this computer when prompted.", "Подключи по USB или Wi-Fi. Разблокируй устройство и подтверди доверие компьютеру.")).size(12.0).color(p.soft));
            });
        } else {
            for d in &status.devices {
                self.device_card(ui, d);
                ui.add_space(3.0);
            }
        }
    }

    fn device_card(&mut self, ui: &mut egui::Ui, device: &Device) {
        let p = self.p();
        let target_code = self
            .status
            .as_ref()
            .and_then(|status| status.mi_id.as_ref())
            .and_then(|mi_id| mi_id.target(&device.udid))
            .map(str::to_owned);
        card(p).show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 1.5;
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(&device.name).strong().size(13.5));
                        if let Some(code) = &target_code {
                            ui.label(
                                RichText::new(code)
                                    .monospace()
                                    .size(11.0)
                                    .color(p.soft),
                            )
                            .on_hover_text(self.t(
                                "Confirmation code for manual iOS requests",
                                "Код подтверждения для ручных запросов iOS",
                            ));
                        }
                    });
                    let subtitle = [
                        device.model.as_deref().unwrap_or(""),
                        device.system.as_deref().unwrap_or(""),
                    ]
                    .into_iter()
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
                    .join(" · ");
                    if !subtitle.is_empty() {
                        ui.label(RichText::new(subtitle).size(11.5).color(p.soft));
                    }
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    pill(
                        ui,
                        if device.online {
                            self.t("Online", "На связи")
                        } else {
                            self.t("Offline", "Не на связи")
                        },
                        if device.online { p.good } else { p.soft },
                        p.muted,
                    );
                    if device.online && !device.transport.is_empty() {
                        let transport = if device.transport.starts_with("wifi") {
                            "Wi-Fi"
                        } else if device.transport.starts_with("usb") {
                            "USB"
                        } else {
                            backend_text(self.ru, &device.transport_label)
                        };
                        ui.label(RichText::new(transport).size(11.5).color(p.soft));
                    }
                    if let Some(count) = device.sideloaded_count {
                        let max = device.sideloaded_limit.unwrap_or(0);
                        ui.label(
                            RichText::new(if max > 0 {
                                format!("{count}/{max} {}", self.t("apps", "прил."))
                            } else {
                                format!("{count} {}", self.t("apps", "прил."))
                            })
                            .size(12.0)
                            .color(p.soft),
                        );
                    }
                });
            });
            if device.developer_mode == Some(false) {
                ui.label(
                    RichText::new(self.t(
                        "Developer Mode is disabled on this device.",
                        "Режим разработчика на этом устройстве выключен.",
                    ))
                    .size(12.0)
                    .color(p.warn),
                );
            }
            let last_verified = device.last_verified_at.or(device.contents_at);
            if !device.online
                || device.verified == Some(false)
                || last_verified.map(|ts| now() - ts > 120.0).unwrap_or(true)
            {
                let text = if let Some(ts) = last_verified {
                    format!(
                        "{} {}",
                        self.t("Last verified:", "Последняя проверка:"),
                        age(ts, self.ru)
                    )
                } else {
                    self.t(
                        "Waiting for a fresh device inventory.",
                        "Ожидаем актуальный список приложений.",
                    )
                    .to_owned()
                };
                ui.label(RichText::new(text).size(11.5).color(p.warn));
            }
            if device.apps.is_empty() {
                ui.label(
                    RichText::new(if last_verified.is_some() {
                        self.t(
                            "No managed or sideloaded apps in the last inventory.",
                            "В последнем списке нет установленных приложений.",
                        )
                    } else {
                        self.t(
                            "Applications not yet loaded.",
                            "Список приложений ещё не получен.",
                        )
                    })
                    .size(12.0)
                    .color(p.soft),
                );
            }
            if !device.apps.is_empty() {
                ui.strong(self.t("Renewal calendar", "Календарь продлений"));
                let due = device.apps.iter().filter(|a| a.renew_soon).count();
                if due > 0 && device.online && device.verified == Some(true) {
                    let text = format!(
                        "{} ({due})",
                        self.t(
                            "Renew apps due within 3 days",
                            "Продлить истекающие за 3 дня"
                        )
                    );
                    if ui
                        .add_enabled(
                            self.idle() && self.status.as_ref().is_some_and(|s| !s.login_needed),
                            Button::new(text),
                        )
                        .clicked()
                    {
                        self.action(
                            ui.ctx(),
                            backend::words(&["renew-soon", "--device", &device.udid]),
                            self.t("Renewing signatures…", "Продление подписей…").into(),
                        );
                    }
                }
            }
            for app in &device.apps {
                ui.separator();
                ui.horizontal(|ui| {
                    self.app_icon(ui, app.icon.as_deref(), &app.name, 26.0);
                    let width = (ui.available_width() - 145.0).max(90.0);
                    ui.allocate_ui_with_layout(
                        egui::vec2(width, 27.0),
                        Layout::top_down(Align::Min),
                        |ui| {
                            ui.set_max_width(width);
                            ui.spacing_mut().item_spacing.y = 0.5;
                            ui.add(
                                egui::Label::new(RichText::new(&app.name).strong().size(13.0))
                                    .truncate(),
                            )
                            .on_hover_text(&app.name);
                            ui.add(
                                egui::Label::new(
                                    RichText::new(format!(
                                        "{} · {}",
                                        app.version, app.expires_text
                                    ))
                                    .size(11.0)
                                    .color(p.soft),
                                )
                                .truncate(),
                            );
                        },
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let color = match app.days_left {
                            Some(x) if x <= 1.0 => p.bad,
                            Some(x) if x <= 3.0 => p.warn,
                            Some(_) => p.good,
                            None => p.soft,
                        };
                        pill(ui, &model::expiry(app.days_left, self.ru), color, p.muted);
                        if app.managed == Some(false) {
                            ui.label(
                                RichText::new(self.t("External", "Внешнее"))
                                    .size(11.0)
                                    .color(p.soft),
                            );
                        }
                    });
                });
                if !app.last_error.is_empty() {
                    ui.label(
                        RichText::new(backend_text(self.ru, &app.last_error))
                            .size(11.5)
                            .color(p.warn),
                    );
                }
            }
        });
    }

    fn app_icon(&mut self, ui: &mut egui::Ui, path: Option<&str>, name: &str, size: f32) {
        if self.icons.len() > 96 {
            self.icons.clear();
        }
        if let Some(path) = path.filter(|s| !s.is_empty()) {
            let texture = self.icons.entry(path.to_owned()).or_insert_with(|| {
                let path = Path::new(path);
                if std::fs::metadata(path).ok()?.len() > 3 * 1024 * 1024 {
                    return None;
                }
                let mut reader = image::ImageReader::open(path).ok()?;
                let dimensions = image::ImageReader::open(path)
                    .ok()?
                    .into_dimensions()
                    .ok()?;
                if dimensions.0 > 2048 || dimensions.1 > 2048 {
                    return None;
                }
                let mut limits = image::Limits::default();
                limits.max_alloc = Some(16 * 1024 * 1024);
                reader.limits(limits);
                let image = reader.decode().ok()?.thumbnail(72, 72).to_rgba8();
                let bitmap = egui::ColorImage::from_rgba_unmultiplied(
                    [image.width() as usize, image.height() as usize],
                    image.as_raw(),
                );
                Some(ui.ctx().load_texture(
                    path.to_string_lossy(),
                    bitmap,
                    egui::TextureOptions::LINEAR,
                ))
            });
            if let Some(texture) = texture {
                ui.add(
                    egui::Image::new((texture.id(), Vec2::splat(size)))
                        .corner_radius(CornerRadius::same(7)),
                );
                return;
            }
        }
        let p = self.p();
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
        ui.painter().rect_filled(
            rect,
            CornerRadius::same(8),
            p.accent.gamma_multiply(if self.dark { 0.22 } else { 0.13 }),
        );
        let monogram: String = name.chars().next().unwrap_or('?').to_uppercase().collect();
        ui.painter().text(
            rect.center(),
            Align2::CENTER_CENTER,
            monogram,
            FontId::proportional(size * 0.5),
            p.accent,
        );
    }

    fn settings_dialog(&mut self, ctx: &egui::Context) {
        if !self.settings_modal {
            return;
        }
        let p = self.p();
        let settings = self.settings.clone();
        let enabled = self.idle() && self.status.is_some();
        let mi_id = self.status.as_ref().and_then(|s| s.mi_id.clone());
        let mi_signed_in = mi_id.as_ref().is_some_and(|m| m.signed_in());
        let mi_error = mi_id
            .as_ref()
            .and_then(|m| m.error_text())
            .map(str::to_owned);
        let mut mi_login = self.mi_login.clone();
        let mut mi_password = self.mi_password.clone();
        let mut mi_submit: Option<(String, String)> = None;
        let mut mi_logout = false;
        let mut language = settings.language.clone();
        let mut mode = settings.renew_mode.clone();
        let mut hour = settings.renew_hour;
        let mut pick = false;
        let mut reset = false;
        let mut close = false;
        let response = egui::Modal::new(Id::new("settings")).show(ctx, |ui| {
            ui.set_width(410.0);
            ui.horizontal(|ui| {
                ui.heading(self.t("Settings", "Настройки"));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    close = ui.button("×").on_hover_text(self.t("Close", "Закрыть")).clicked();
                    if self.busy.is_some() { ui.spinner(); }
                });
            });
            ui.separator();
            ui.add_enabled_ui(enabled, |ui| {
                ui.label(RichText::new(self.t("Mi ID", "Mi ID")).strong());
                ui.horizontal(|ui| {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if mi_signed_in {
                            pill(
                                ui,
                                self.t("Signed in", "Вход выполнен"),
                                p.good,
                                p.muted,
                            );
                        } else {
                            pill(
                                ui,
                                self.t("Not signed in", "Вход не выполнен"),
                                p.soft,
                                p.muted,
                            );
                        }
                    });
                });
                if mi_signed_in {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(mi_id.as_ref().map(|m| m.login.clone()).unwrap_or_default())
                                .strong(),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            mi_logout = ui
                                .add_enabled(self.idle(), Button::new(self.t("Sign out", "Выйти")))
                                .clicked();
                        });
                    });
                } else {
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut mi_login)
                                .hint_text(self.t("Login", "Логин"))
                                .desired_width(120.0),
                        );
                        ui.add(
                            egui::TextEdit::singleline(&mut mi_password)
                                .password(true)
                                .hint_text(self.t("Password", "Пароль"))
                                .desired_width(120.0),
                        );
                        let can_submit = !mi_login.trim().is_empty() && !mi_password.is_empty();
                        if ui
                            .add_enabled(can_submit, primary(self.t("Sign in", "Войти"), p))
                            .clicked()
                        {
                            mi_submit = Some((mi_login.trim().to_owned(), mi_password.clone()));
                        }
                    });
                }
                if let Some(error) = &mi_error {
                    ui.label(
                        RichText::new(format!("Mi ID: {}", backend_text(self.ru, error)))
                            .size(11.5)
                            .color(p.bad),
                    );
                }
                ui.label(
                    RichText::new(self.t(
                        "Signing in enables IPA autoloading. MiLoadly also works without signing in.",
                        "Вход включает автозагрузку IPA. Без входа MiLoadly тоже работает.",
                    ))
                    .size(11.5)
                    .color(p.soft),
                );
                if mi_signed_in {
                    ui.label(
                        RichText::new(self.t(
                            "Codes next to phone names confirm manual iOS requests.",
                            "Коды рядом с именами телефонов подтверждают ручные запросы iOS.",
                        ))
                        .size(11.5)
                        .color(p.soft),
                    );
                }
                ui.separator();
                ui.horizontal(|ui| {
                    ui.label(RichText::new(self.t("Language", "Язык")).strong());
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        egui::ComboBox::from_id_salt("language-choice")
                            .width(165.0)
                            .selected_text(language_name(&language, self.ru))
                            .show_ui(ui, |ui| {
                                for &choice in CHOICES {
                                    ui.selectable_value(&mut language, choice.into(), language_name(choice, self.ru));
                                }
                            });
                    });
                });
                ui.separator();
                ui.label(RichText::new(self.t("Automatic renewal", "Автопродление")).strong());
                ui.horizontal(|ui| {
                    ui.label(self.t("Schedule", "Расписание"));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        egui::ComboBox::from_id_salt("renew-mode-choice")
                            .width(220.0)
                            .selected_text(renew_mode_name(&mode, self.ru))
                            .show_ui(ui, |ui| {
                                for choice in ["adaptive", "daily", "before_3_days", "before_1_day"] {
                                    ui.selectable_value(&mut mode, choice.into(), renew_mode_name(choice, self.ru));
                                }
                            });
                    });
                });
                ui.add_enabled_ui(matches!(mode.as_str(), "daily" | "adaptive"), |ui| ui.horizontal(|ui| {
                    ui.label(self.t("Daily hour (local time)", "Час продления (местное время)"));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        egui::ComboBox::from_id_salt("renew-hour-choice")
                            .width(130.0)
                            .selected_text(hour_name(hour, self.ru))
                            .show_ui(ui, |ui| {
                                ui.selectable_value(&mut hour, None, hour_name(None, self.ru));
                                for value in 0..24 {
                                    ui.selectable_value(&mut hour, Some(value), hour_name(Some(value), self.ru));
                                }
                            });
                    });
                }));
                ui.label(RichText::new(self.t("Hour applies to daily or eligible adaptive renewals. The device must be reachable and the background agent running.", "Час применяется при ежедневном и подходящем адаптивном продлении. Нужны доступное устройство и работающий фоновый агент.")).size(11.5).color(p.soft));
                ui.separator();
                ui.label(RichText::new(self.t("Watched IPA folder", "Папка с IPA")).strong());
                Frame::new().fill(p.muted).corner_radius(CornerRadius::same(6)).inner_margin(Margin::same(7)).show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    let value = if settings.apps_dir.is_empty() { self.t("Not reported", "Не указана") } else { &settings.apps_dir };
                    ui.add(egui::Label::new(RichText::new(value).monospace().size(11.5)).wrap()).on_hover_text(value);
                });
                ui.horizontal(|ui| {
                    pick = ui.add(primary(self.t("Choose folder…", "Выбрать папку…"), p)).clicked();
                    reset = ui.add_enabled(!settings.default_apps_dir.is_empty() && settings.apps_dir != settings.default_apps_dir, Button::new(self.t("Reset to default", "Сбросить"))).clicked();
                });
                ui.label(RichText::new(self.t("Existing IPA files stay in the old folder. Only the watched folder changes.", "Существующие IPA останутся в прежней папке. Изменится только отслеживаемая папка.")).size(11.5).color(p.soft));
                ui.label(
                    RichText::new(self.t(
                        "Auto-update means auto-installing new versions of already installed apps. New apps still require approval.",
                        "Автообновление означает автоустановку новых версий уже установленных приложений. Новые приложения требуют подтверждения.",
                    ))
                    .size(11.5)
                    .color(p.soft),
                );
            });
            if let Some((error, true)) = &self.message {
                ui.label(RichText::new(error).size(11.5).color(p.bad));
            }
            ui.add_space(5.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                close |= ui.button(self.t("Done", "Готово")).clicked();
            });
        });
        if let Some((login, password)) = mi_submit {
            self.mi_login = login.clone();
            self.mi_password.clear();
            self.mi_login(ctx, login, password);
        } else {
            self.mi_login = mi_login;
            self.mi_password = mi_password;
            if mi_logout {
                self.mi_login.clear();
                self.mi_password.clear();
                self.mi_logout(ctx);
            }
        }
        if close || response.should_close() {
            self.settings_modal = false;
            self.mi_password.clear();
        }
        if language != settings.language {
            self.ru = Lang::preferred(&language);
            self.change_settings(ctx, backend::words(&["--language", &language]));
        } else if mode != settings.renew_mode {
            self.change_settings(ctx, backend::words(&["--renew-mode", &mode]));
        } else if hour != settings.renew_hour {
            let value = hour.map_or_else(|| "none".into(), |hour| hour.to_string());
            self.change_settings(ctx, backend::words(&["--renew-hour", &value]));
        } else if reset {
            self.change_settings(ctx, backend::words(&["--reset-apps-dir"]));
        } else if pick {
            self.pick_apps_folder(ctx);
        }
    }

    fn required_update_dialog(&mut self, ctx: &egui::Context) {
        let Some(release) = self.mandatory_update().cloned() else {
            return;
        };
        let p = self.p();
        let mut apply = false;
        let mut exit = false;
        egui::Modal::new(Id::new("update-required")).show(ctx, |ui| {
            ui.set_width(380.0);
            ui.heading(self.t("Update required", "Требуется обновление"));
            ui.add_space(3.0);
            ui.label(
                RichText::new(format!("{VERSION}  →  {}", release.version))
                    .strong()
                    .size(20.0)
                    .color(p.accent),
            );
            ui.label(
                RichText::new(format!(
                    "{} · {:.1} MB",
                    release.asset_name,
                    release.bytes as f64 / 1_000_000.0
                ))
                .size(11.5)
                .color(p.soft),
            );
            if !release.notes.is_empty() {ui.label(&release.notes);}
            ui.label(self.t(
                "This version is no longer supported. Update to continue.",
                "Эта версия больше не поддерживается. Обновитесь, чтобы продолжить.",
            ));
            if let Some(error) = &self.update_error {
                ui.label(RichText::new(error).size(12.0).color(p.bad));
            } else {
                ui.label(
                    RichText::new(self.t(
                        "MiLoadly will verify the downloaded GitHub release before replacing the current installation. The app closes and restarts only after the update has been prepared.",
                        "MiLoadly проверит скачанный релиз GitHub перед заменой текущей установки. Приложение закроется и перезапустится только после подготовки обновления.",
                    ))
                    .size(12.0)
                    .color(p.soft),
                );
            }
            ui.hyperlink_to(
                self.t("Release notes", "Описание релиза"),
                &release.release_url,
            );
            if self.updating {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(
                        RichText::new(self.t(
                            "Downloading update…",
                            "Обновление загружается…",
                        ))
                        .size(12.0)
                        .color(p.soft),
                    );
                });
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                exit = ui.button(self.t("Exit", "Выйти")).clicked();
                let label = if self.update_failed {
                    self.t("Retry", "Повторить")
                } else {
                    self.t("Download & update", "Скачать и обновить")
                };
                apply = ui
                    .add_enabled(self.idle() && !self.fixture, primary(label, p))
                    .clicked();
            });
        });
        if exit {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        } else if apply {
            self.start_update(ctx, release);
        }
    }

    fn dialogs(&mut self, ctx: &egui::Context) {
        let p = self.p();
        if self.mandatory_update().is_some() {
            self.required_update_dialog(ctx);
            return;
        }
        if self.settings_modal && !self.update_modal {
            self.settings_dialog(ctx);
        }
        if self.install_confirm {
            let status = self.status.clone().unwrap_or_default();
            let target = self
                .selected_device
                .as_ref()
                .and_then(|id| status.devices.iter().find(|d| d.udid == *id))
                .cloned();
            let names = status
                .apps
                .iter()
                .filter(|a| self.selected.contains(&a.bundle_id))
                .map(|a| format!("{} {}", a.name, a.version))
                .collect::<Vec<_>>();
            let mut confirm = false;
            let mut cancel = false;
            let response = egui::Modal::new(Id::new("install-confirm")).show(ctx, |ui| {
                ui.set_width(360.0);
                ui.heading(self.t("Approve installation", "Подтвердить установку"));
                if let Some(device) = &target { ui.label(format!("{}: {}", self.t("Target", "Устройство"), device.name)); }
                for name in names.iter().take(8) { ui.label(format!("• {name}")); }
                if names.len() > 8 { ui.label(format!("+{}", names.len() - 8)); }
                ui.label(RichText::new(self.t("Only this device and these selected applications will be approved. Offline devices are queued until they reconnect.", "Будет разрешена установка выбранных приложений только на это устройство. Для устройства не на связи установка встанет в очередь.")).size(12.0).color(p.soft));
                ui.add_space(8.0);
                ui.horizontal(|ui| { cancel = ui.button(self.t("Cancel", "Отмена")).clicked(); confirm = ui.add_enabled(self.idle() && target.is_some() && !names.is_empty(), primary(self.t("Approve", "Подтвердить"), p)).clicked(); });
            });
            if confirm {
                self.install_confirm = false;
                let mut args = backend::words(&["install", "--device", &target.unwrap().udid]);
                args.extend(
                    status
                        .apps
                        .iter()
                        .filter(|app| self.selected.contains(&app.bundle_id))
                        .map(|app| OsString::from(&app.bundle_id)),
                );
                self.action(
                    ctx,
                    args,
                    self.t("Authorizing installation…", "Подтверждение установки…")
                        .into(),
                );
            } else if cancel || response.should_close() {
                self.install_confirm = false;
            }
        }
        if self.logout_confirm {
            let mut confirm = false;
            let mut cancel = false;
            let response = egui::Modal::new(Id::new("logout-confirm")).show(ctx, |ui| {
                ui.set_width(320.0); ui.heading(self.t("Sign out of Apple ID?", "Выйти из Apple ID?"));
                ui.label(self.t("The selected saved account will be removed. Apps installed on devices are not deleted.", "Выбранный сохранённый аккаунт будет удалён. Установленные приложения останутся на устройствах."));
                ui.horizontal(|ui| { cancel = ui.button(self.t("Cancel", "Отмена")).clicked(); confirm = ui.add_enabled(self.idle(), Button::new(RichText::new(self.t("Sign out", "Выйти")).color(p.bad))).clicked(); });
            });
            if confirm {
                self.logout_confirm = false;
                self.action(
                    ctx,
                    backend::words(&["logout"]),
                    self.t("Signing out…", "Выход…").into(),
                );
            } else if cancel || response.should_close() {
                self.logout_confirm = false;
            }
        }
        if self.update_modal {
            if let Some(release) = self.update_offer.clone() {
                let mut apply = false;
                let mut later = false;
                let response = egui::Modal::new(Id::new("update-offer")).show(ctx, |ui| {
                    ui.set_width(360.0); ui.heading(self.t("A new MiLoadly version is available", "Вышла новая версия MiLoadly"));
                    ui.add_space(3.0); ui.label(RichText::new(format!("{VERSION}  →  {}", release.version)).strong().size(20.0).color(p.accent));
                    ui.label(RichText::new(format!("{} · {:.1} MB", release.asset_name, release.bytes as f64 / 1_000_000.0)).size(11.5).color(p.soft));
                    if !release.notes.is_empty() {ui.label(&release.notes);}
                    ui.label(self.t("MiLoadly will verify the downloaded GitHub release before replacing the current installation. The app closes and restarts only after the update has been prepared.", "MiLoadly проверит скачанный релиз GitHub перед заменой текущей установки. Приложение закроется и перезапустится только после подготовки обновления."));
                    ui.hyperlink_to(self.t("Release notes", "Описание релиза"), &release.release_url);
                    ui.add_space(8.0);
                    ui.horizontal(|ui| { later = ui.button(self.t("Later", "Позже")).clicked(); apply = ui.add_enabled(self.idle(), primary(self.t("Download & update", "Скачать и обновить"), p)).clicked(); });
                });
                if apply {
                    self.start_update(ctx, release);
                } else if later || response.should_close() {
                    self.dismiss_update();
                }
            } else {
                self.dismiss_update();
            }
        }
    }

    pub fn render(&mut self, ctx: &egui::Context) {
        self.drain_events(ctx);
        if self.mandatory_update().is_some() {
            ctx.request_repaint_after(Duration::from_secs(1));
            self.required_update_dialog(ctx);
            return;
        }
        if self.idle()
            && self.status.is_some()
            && self.last_refresh.elapsed() >= Duration::from_secs(12)
            && !self.install_confirm
            && !self.logout_confirm
            && !self.update_modal
            && !self.settings_modal
        {
            self.refresh(ctx, false, false);
        }
        ctx.request_repaint_after(Duration::from_secs(1));
        let drop = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .filter_map(|file| file.path.clone())
                .collect::<Vec<_>>()
        });
        if !drop.is_empty() && !self.fixture {
            self.import(ctx, drop);
        }
        let p = self.p();
        egui::TopBottomPanel::top("toolbar")
            .frame(
                Frame::new()
                    .fill(p.card)
                    .inner_margin(Margin::symmetric(14, 8)),
            )
            .show(ctx, |ui| self.header(ui));
        if let Some((message, error)) = &self.message {
            let message = message.clone();
            let error = *error;
            egui::TopBottomPanel::bottom("message")
                .frame(
                    Frame::new()
                        .fill(p.card)
                        .inner_margin(Margin::symmetric(14, 6)),
                )
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(if error { "!" } else { "✓" })
                                .color(if error { p.bad } else { p.good })
                                .strong(),
                        );
                        ui.add(
                            egui::Label::new(
                                RichText::new(backend_text(self.ru, &message))
                                    .color(if error { p.bad } else { p.soft })
                                    .size(12.0),
                            )
                            .wrap(),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.small_button("×").clicked() {
                                self.message = None;
                            }
                        });
                    });
                });
        }
        egui::CentralPanel::default().frame(Frame::new().fill(p.bg).inner_margin(Margin::same(14))).show(ctx, |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                if let Some(status) = self.status.clone() {
                    if !status.agent_running {
                        card(p).show(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            ui.horizontal_wrapped(|ui| {
                                ui.label(RichText::new("!").color(p.warn).strong());
                                ui.label(RichText::new(self.t("Background agent is off", "Фоновый агент выключен")).size(12.0).strong()).on_hover_text(self.t("The agent renews signatures and processes approved queue items even when this window is closed.", "Агент автоматически продлевает подписи и обрабатывает подтверждённые задачи, даже когда окно закрыто."));
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if ui.add_enabled(self.idle(), Button::new(self.t("Enable background agent", "Включить фоновый агент"))).clicked() { self.action(ui.ctx(), backend::words(&["setup"]), self.t("Starting agent…", "Запуск агента…").into()); }
                                });
                            });
                        });
                        ui.add_space(7.0);
                    }
                    self.limits(ui, &status); ui.add_space(7.0);
                    self.accounts(ui, &status); ui.add_space(7.0);
                    self.queue(ui, &status); ui.add_space(7.0);
                    self.devices(ui, &status); ui.add_space(4.0);
                } else {
                    ui.add_space(40.0); ui.vertical_centered(|ui| {
                        if self.busy.is_some() { ui.spinner(); ui.label(self.t("Loading local state…", "Загрузка локального состояния…")); }
                        else { ui.heading(self.t("Could not load MiLoadly", "Не удалось загрузить MiLoadly")); ui.label(self.t("Make sure the backend is present in the backend folder.", "Убедись, что исполняемый файл ядра находится в папке backend.")); if ui.button(self.t("Retry", "Повторить")).clicked() { self.refresh(ctx, true, false); } }
                    });
                }
            });
        });
        if ctx.input(|i| {
            i.raw.hovered_files.iter().any(|f| {
                f.path.as_ref().is_some_and(|path| {
                    path.extension()
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("ipa"))
                })
            })
        }) && !self.fixture
        {
            let rect = ctx.screen_rect().shrink(8.0);
            let painter = ctx.layer_painter(egui::LayerId::new(
                egui::Order::Foreground,
                Id::new("drag-overlay"),
            ));
            painter.rect(
                rect,
                CornerRadius::same(12),
                p.accent.gamma_multiply(0.16),
                Stroke::new(2.0_f32, p.accent),
                egui::StrokeKind::Inside,
            );
            painter.text(
                rect.center(),
                Align2::CENTER_CENTER,
                self.t("Drop to import IPA", "Отпусти, чтобы добавить IPA"),
                FontId::proportional(26.0),
                p.title,
            );
        }
        self.dialogs(ctx);
    }
}

impl eframe::App for MiLoadly {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let dark = ctx.style().visuals.dark_mode;
        if self.dark != dark {
            self.dark = dark;
            style(ctx, dark);
        }
        self.render(ctx);
    }
}

fn device_label(device: &Device, status: &Status, ru: Lang) -> String {
    let mut text = device.name.clone();
    if let Some(code) = status
        .mi_id
        .as_ref()
        .and_then(|mi_id| mi_id.target(&device.udid))
    {
        text.push_str(" · ");
        text.push_str(code);
    }
    if !device.online {
        text.push_str(tr(ru, " (offline)", " (не на связи)"));
    }
    text
}

fn language_name(value: &str, ru: Lang) -> &'static str {
    match value {
        "ru" => "Русский",
        "en" => "English",
        "de" => "Deutsch",
        "es" => "Español",
        "fr" => "Français",
        _ => tr(ru, "System", "Системный"),
    }
}

fn renew_mode_name(value: &str, ru: Lang) -> &'static str {
    match value {
        "daily" => tr(ru, "Daily", "Ежедневно"),
        "before_3_days" => tr(ru, "3 days before expiration", "За 3 дня до истечения"),
        "before_1_day" => tr(ru, "1 day before expiration", "За день до истечения"),
        _ => tr(ru, "Adaptive", "Адаптивно"),
    }
}
fn hour_name(value: Option<u8>, ru: Lang) -> String {
    value.map_or_else(
        || tr(ru, "Any time", "Любое время").into(),
        |n| format!("{n:02}:00"),
    )
}

fn card(p: Palette) -> Frame {
    Frame::new()
        .fill(p.card)
        .stroke(Stroke::new(1.0_f32, p.border))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::same(8))
}
fn section(ui: &mut egui::Ui, title: &str, p: Palette) {
    ui.label(RichText::new(title).size(13.5).strong().color(p.title));
}
fn primary(label: impl Into<String>, p: Palette) -> Button<'static> {
    Button::new(RichText::new(label.into()).color(Color32::WHITE).strong())
        .fill(p.accent)
        .stroke(Stroke::NONE)
        .corner_radius(CornerRadius::same(8))
        .min_size(egui::vec2(95.0, 28.0))
}
fn pill(ui: &mut egui::Ui, label: &str, color: Color32, muted: Color32) {
    Frame::new()
        .fill(muted)
        .corner_radius(CornerRadius::same(6))
        .inner_margin(Margin::symmetric(6, 2))
        .show(ui, |ui| {
            ui.label(RichText::new(label).size(11.0).strong().color(color));
        });
}
fn info(ui: &mut egui::Ui, id: &str, title: &str, description: &str, p: Palette) {
    let popup = ui.make_persistent_id(("help", id));
    let response = ui
        .add(
            Button::new(RichText::new("!").size(11.0).strong().color(p.accent))
                .fill(p.muted)
                .stroke(Stroke::NONE)
                .corner_radius(CornerRadius::same(20))
                .min_size(egui::vec2(19.0, 19.0)),
        )
        .on_hover_text(description);
    if response.clicked() {
        ui.memory_mut(|m| m.toggle_popup(popup));
    }
    egui::popup_below_widget(
        ui,
        popup,
        &response,
        egui::PopupCloseBehavior::CloseOnClickOutside,
        |ui| {
            ui.set_max_width(315.0);
            ui.set_min_width(240.0);
            ui.label(RichText::new(title).strong().size(14.0));
            ui.label(description);
        },
    );
}
fn switch(ui: &mut egui::Ui, value: &mut bool, label: &str, p: Palette) -> egui::Response {
    // Allocate the entire label and switch as one focusable, keyboard-activatable control.
    let label_galley =
        ui.painter()
            .layout_no_wrap(label.to_owned(), FontId::proportional(13.0), p.title);
    let (rect, mut response) = ui.allocate_exact_size(
        egui::vec2(34.0 + label_galley.size().x + 7.0, 24.0),
        Sense::click(),
    );
    if response.clicked() {
        *value = !*value;
        response.mark_changed();
    }
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::Checkbox, ui.is_enabled(), *value, label)
    });
    let track = egui::Rect::from_center_size(
        egui::pos2(rect.left() + 17.0, rect.center().y),
        egui::vec2(32.0, 18.0),
    );
    let fill = if *value { p.accent } else { p.muted };
    ui.painter().rect(
        track,
        CornerRadius::same(12),
        fill,
        Stroke::new(
            if response.hovered() || response.has_focus() {
                1.4_f32
            } else {
                0.8_f32
            },
            if response.hovered() || response.has_focus() {
                p.accent
            } else {
                p.border
            },
        ),
        egui::StrokeKind::Inside,
    );
    let knob_x = if *value {
        track.right() - 9.0
    } else {
        track.left() + 9.0
    };
    ui.painter().circle_filled(
        egui::pos2(knob_x, track.center().y),
        6.5,
        if *value || !p.bg.is_opaque() {
            Color32::WHITE
        } else {
            p.soft
        },
    );
    ui.painter().galley(
        egui::pos2(
            rect.left() + 41.0,
            rect.center().y - label_galley.size().y / 2.0,
        ),
        label_galley,
        p.title,
    );
    response
}
fn progress(ui: &mut egui::Ui, fraction: Option<f32>, tint: Color32, p: Palette) {
    let (rect, _) = ui.allocate_exact_size(
        egui::vec2(ui.available_width().max(10.0), 4.0),
        Sense::hover(),
    );
    ui.painter()
        .rect_filled(rect, CornerRadius::same(3), p.muted);
    if let Some(f) = fraction {
        let fill = egui::Rect::from_min_size(rect.min, egui::vec2(rect.width() * f, rect.height()));
        ui.painter().rect_filled(fill, CornerRadius::same(3), tint);
    }
}
fn quota_details(ui: &mut egui::Ui, limits: &Limits, ru: Lang, p: Palette) {
    for t in &limits.certificates.by_type {
        ui.label(
            RichText::new(format!("{}: {}/{}", t.name, t.active, t.limit))
                .size(12.0)
                .color(p.soft),
        );
    }
    for item in &limits.devices.items {
        ui.label(
            RichText::new(format!(
                "{} {} · {}",
                item.name, item.device_class, item.expires_text
            ))
            .size(12.0)
            .color(p.soft),
        );
    }
    for item in &limits.app_ids.items {
        ui.label(
            RichText::new(format!("{} · {}", item.name, item.identifier))
                .size(12.0)
                .color(p.soft),
        );
    }
    if limits.certificates.by_type.is_empty()
        && limits.devices.items.is_empty()
        && limits.app_ids.items.is_empty()
    {
        ui.label(tr(
            ru,
            "No additional details.",
            "Дополнительных данных нет.",
        ));
    }
}
fn now() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs_f64()
}
fn age(timestamp: f64, ru: Lang) -> String {
    let seconds = (now() - timestamp).max(0.0) as u64;
    if seconds < 60 {
        tr(ru, "just now", "только что").into()
    } else if seconds < 3600 {
        format!("{} {}", seconds / 60, tr(ru, "min ago", "мин назад"))
    } else if seconds < 86400 {
        format!("{} {}", seconds / 3600, tr(ru, "h ago", "ч назад"))
    } else {
        format!("{} {}", seconds / 86400, tr(ru, "days ago", "дн назад"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn full() -> Status {
        serde_json::from_str(include_str!("../fixtures/full-status.json")).unwrap()
    }
    fn test_runtime() -> Runtime {
        Runtime {
            cli: PathBuf::from("/nonexistent/fixture/miloadly"),
            updater: PathBuf::from("/nonexistent/fixture/miloadly-updater"),
            install_dir: PathBuf::from("/nonexistent/fixture"),
        }
    }
    #[test]
    fn headless_render_light_dark_ru_en_min_and_large() {
        for dark in [false, true] {
            for ru in [Lang::En, Lang::Ru, Lang::De, Lang::Es, Lang::Fr] {
                for width in [650.0, 1000.0] {
                    let ctx = egui::Context::default();
                    ctx.set_visuals(if dark {
                        egui::Visuals::dark()
                    } else {
                        egui::Visuals::light()
                    });
                    let mut gui = MiLoadly::new(&ctx, test_runtime(), Some(full()));
                    gui.ru = ru;
                    let input = egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(width, 760.0),
                        )),
                        ..Default::default()
                    };
                    let result = ctx.run(input, |ctx| gui.render(ctx));
                    assert!(!result.shapes.is_empty());
                    assert_eq!(gui.selected_device.as_deref(), Some("device-1"));
                    assert!(gui.busy.is_none()); // fixture mode cannot invoke a real backend
                    assert_eq!(gui.status.as_ref().unwrap().devices.len(), 2);
                }
            }
        }
    }
    #[test]
    fn headless_settings_dialog_and_language_follow_status() {
        for (ru, language) in [
            (Lang::En, "en"),
            (Lang::Ru, "ru"),
            (Lang::De, "de"),
            (Lang::Es, "es"),
            (Lang::Fr, "fr"),
        ] {
            let ctx = egui::Context::default();
            let mut status = full();
            status.settings = Some(Settings {
                language: language.into(),
                renew_mode: "daily".into(),
                renew_hour: Some(23),
                apps_dir: "/a/very/long/fixture/path/which/must/wrap/and/not/overflow/the/dialog"
                    .repeat(3),
                default_apps_dir: "/default".into(),
            });
            let mut gui = MiLoadly::new(&ctx, test_runtime(), Some(status));
            assert_eq!(gui.ru, ru);
            assert_eq!(gui.settings.renew_hour, Some(23));
            gui.settings_modal = true;
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(650.0, 570.0),
                )),
                ..Default::default()
            };
            let output = ctx.run(input, |ctx| gui.render(ctx));
            assert!(!output.shapes.is_empty());
            assert!(gui.settings_modal);
            assert!(gui.busy.is_none());
            assert_eq!(hour_name(Some(23), ru), "23:00");
        }
    }

    #[test]
    fn headless_first_launch_and_empty_inventory() {
        let ctx = egui::Context::default();
        let mut gui = MiLoadly::new(
            &ctx,
            test_runtime(),
            Some(Status {
                login_needed: true,
                ..Default::default()
            }),
        );
        let result = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(650.0, 570.0),
                )),
                ..Default::default()
            },
            |ctx| gui.render(ctx),
        );
        assert!(!result.shapes.is_empty());
        assert!(gui.selected.is_empty());
        assert!(gui.selected_device.is_none());
    }
    fn test_release(mandatory: bool) -> Release {
        Release {
            version: "0.5.0-beta.5".into(),
            tag: "v0.5.0-beta.5".into(),
            asset_name: "MiLoadly-0.5.0-beta.5-windows-x64.zip".into(),
            bytes: 100,
            sha256: "test".into(),
            release_url: "https://github.com/Mihaliks/MiLoadly/releases/tag/v0.5.0-beta.5".into(),
            mandatory,
            notes: String::new(),
        }
    }
    #[test]
    fn mandatory_update_cannot_be_dismissed_and_survives_offline_checks() {
        let ctx = egui::Context::default();
        let mut gui = MiLoadly::new(&ctx, test_runtime(), Some(full()));
        gui.update_offer = Some(test_release(true));
        gui.update_modal = true;
        gui.dismiss_update();
        assert!(gui.update_modal);
        assert!(gui.mandatory_update().is_some());
        let _ = gui.tx.send(Event::UpdateCheck(Ok(None)));
        let _ = gui
            .tx
            .send(Event::UpdateApply(Err("download failed".into())));
        let result = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(650.0, 570.0),
                )),
                ..Default::default()
            },
            |ctx| gui.render(ctx),
        );
        assert!(!result.shapes.is_empty());
        assert!(gui.mandatory_update().is_some());
        assert!(gui.update_failed);
        assert_eq!(gui.update_error.as_deref(), Some("download failed"));
    }
    #[test]
    fn recommended_update_remains_dismissible() {
        let ctx = egui::Context::default();
        let mut gui = MiLoadly::new(&ctx, test_runtime(), Some(full()));
        let mut release = test_release(false);
        release.version = "0.5.0-beta.4".into();
        gui.update_offer = Some(release);
        gui.update_modal = true;
        gui.dismiss_update();
        assert!(!gui.update_modal);
        assert!(gui.mandatory_update().is_none());
        assert!(gui.update_offer.is_some());
    }
    #[test]
    fn device_labels_show_registered_target_codes_only_when_signed_in() {
        let status = full();
        assert_eq!(
            device_label(&status.devices[0], &status, Lang::En),
            "Demo iPhone · ABCDEF1234"
        );
        assert_eq!(
            device_label(&status.devices[1], &status, Lang::En),
            "Another iPad (offline)"
        );
        let mut signed_out = status.clone();
        signed_out.mi_id.as_mut().unwrap().login.clear();
        assert_eq!(
            device_label(&signed_out.devices[0], &signed_out, Lang::En),
            "Demo iPhone"
        );
        let mut without_targets = status.clone();
        without_targets.mi_id.as_mut().unwrap().targets.clear();
        assert_eq!(
            device_label(&without_targets.devices[0], &without_targets, Lang::En),
            "Demo iPhone"
        );
    }
    #[test]
    fn fresh_status_removes_deleted_queue_entries_and_keeps_user_choice() {
        let ctx = egui::Context::default();
        let mut gui = MiLoadly::new(&ctx, test_runtime(), Some(full()));
        assert_eq!(gui.selected.len(), 2);
        gui.selected.remove("test.example.new");
        let mut fresh = full();
        fresh.apps.remove(0);
        fresh.devices.clear();
        gui.apply_status(fresh);
        assert!(gui.selected.is_empty());
        assert!(gui.selected_device.is_none());
    }
}
