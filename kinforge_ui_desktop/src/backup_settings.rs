//! Checked configuration edits. The worker probes the destination before
//! saving, and never modifies the active database path or unrelated settings.
use super::*;
use kinforge_config::BackupPolicy;

pub(super) struct Editor {
    path: PathBuf,
    expected: Option<Config>,
    draft: BackupPolicy,
    active: BackupPolicy,
    secondary: String,
    enabled: bool,
    confirmed: bool,
    pub(super) error: Option<String>,
}
pub(super) struct SaveRequest {
    path: PathBuf,
    expected: Option<Config>,
    disk: Config,
    database: PathBuf,
    policy: BackupPolicy,
}
impl SaveRequest {
    pub(super) fn execute(self) -> Result<BackupPolicy, kinforge_core::KinforgeError> {
        Application::validate_backup_policy(&self.database, &self.policy)?;
        self.disk.save_checked(&self.path, self.expected.as_ref())?;
        Ok(self.policy)
    }
}
impl Editor {
    pub(super) fn load(path: Option<PathBuf>, active: &Config) -> Result<Self, String> {
        let path = path.ok_or_else(|| "Cannot locate configuration file".to_string())?;
        let expected = Config::load_optional(&path).map_err(|e| e.to_string())?;
        let current = BackupPolicy::from_config(active);
        let draft = expected
            .as_ref()
            .map(BackupPolicy::from_config)
            .unwrap_or_else(|| current.clone());
        let enabled = draft.secondary_backup_dir.is_some();
        let secondary = draft
            .secondary_backup_dir
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        Ok(Self {
            path,
            expected,
            draft,
            active: current,
            secondary,
            enabled,
            confirmed: false,
            error: None,
        })
    }
    fn policy(&self) -> BackupPolicy {
        let mut p = self.draft.clone();
        p.secondary_backup_dir = if self.enabled {
            Some(PathBuf::from(self.secondary.trim()))
        } else {
            None
        };
        p
    }
    fn weakens(&self) -> bool {
        let p = self.policy();
        p.reduces_protection(&self.active)
            || self
                .expected
                .as_ref()
                .is_some_and(|cfg| p.reduces_protection(&BackupPolicy::from_config(cfg)))
    }
    fn request(&self, active: &Config) -> Result<SaveRequest, String> {
        let policy = self.policy();
        if self.weakens() && !self.confirmed {
            return Err("Confirm the reduction in backup protection before saving.".into());
        }
        if self.enabled && self.secondary.trim().is_empty() {
            return Err("Enter a secondary backup directory.".into());
        }
        let mut disk = self.expected.clone().unwrap_or_default();
        // In a new configuration persist the normal default database path,
        // not a one-off --db override or a manually opened research tree.
        policy.apply(&mut disk);
        disk.validate().map_err(|e| e.to_string())?;
        Ok(SaveRequest {
            path: self.path.clone(),
            expected: self.expected.clone(),
            disk,
            database: active.database_path.clone(),
            policy,
        })
    }
}
impl KinforgeApp {
    pub(super) fn backup_settings_window(&mut self, ctx: &egui::Context) {
        let Some(mut e) = self.backup_settings.take() else {
            return;
        };
        let Some(app) = &self.app else {
            return;
        };
        let mut open = true;
        let (mut save, mut cancel, mut reload) = (false, false, false);
        egui::Window::new("Edit backup settings").id(egui::Id::new("backup_settings_editor")).open(&mut open).default_width(620.0).show(ctx,|ui|{
            ui.label(format!("Configuration: {}",e.path.display()));
            ui.label(format!("Active database: {}",app.config.database_path.display()));
            ui.label("Settings apply to this session and future sessions using this configuration file.");
            if BackupPolicy::from_config(&app.config)!=e.draft&&e.expected.as_ref().is_some_and(|cfg|BackupPolicy::from_config(cfg)!=e.active){
                ui.colored_label(crate::desktop_style::tone(ui,[250,216,110],[125,67,8]),"Saved configuration differs from the active session; review the values before applying.");
            }
            ui.add_enabled_ui(!self.settings_saving,|ui|{
                let before=e.policy();
                ui.checkbox(&mut e.draft.backup_on_open,"Create a backup when opening an existing database");
                ui.checkbox(&mut e.draft.backup_on_close,"Back up changed data before closing");
                ui.horizontal(|ui|{ui.label("Periodic backup interval (minutes; 0 disables)");ui.add(egui::DragValue::new(&mut e.draft.automatic_backup_minutes).range(0..=u32::MAX));});
                ui.horizontal(|ui|{ui.label("Ordinary backups retained per destination");ui.add(egui::DragValue::new(&mut e.draft.max_backups).range(1..=u32::MAX));});
                ui.checkbox(&mut e.enabled,"Independent secondary backup");
                if e.enabled{ui.label("Absolute local or network directory");ui.text_edit_singleline(&mut e.secondary);}
                ui.label("Use a different physical drive or NAS for independent recovery. Changing destination keeps existing copies; retention applies on future verified backups.");
                ui.label("Protected recovery points are never pruned by ordinary retention.");
                if before!=e.policy(){e.confirmed=false;e.error=None;}
                if e.weakens(){ui.colored_label(crate::desktop_style::tone(ui,[250,216,110],[125,67,8]),"This change reduces backup protection.");ui.checkbox(&mut e.confirmed,"I understand and approve the reduction.");}
                ui.horizontal(|ui|{
                    save=tracked_action(ui,"Save backup settings").clicked();
                    reload=tracked_action(ui,"Reload settings").clicked();
                    cancel=tracked_action(ui,"Cancel settings").clicked();
                });
            });
            if self.settings_saving{ui.spinner();ui.label("Checking destination and saving configuration…");}
            else if self.backup_job.is_some(){ui.label("A backup is active; save after it completes.");}
            if let Some(err)=&e.error{ui.colored_label(egui::Color32::RED,err);}
        });
        if self.settings_saving {
            self.backup_settings = Some(e);
            return;
        }
        if cancel || !open {
            return;
        }
        if reload {
            match Editor::load(Some(e.path.clone()), &app.config) {
                Ok(v) => e = v,
                Err(err) => e.error = Some(err),
            }
        }
        if save {
            if self.backup_job.is_some() {
                e.error = Some("Wait for the active backup to finish.".into());
            } else {
                match e.request(&app.config) {
                    Ok(request) => {
                        match self.start_backup_job(BackupWork::Settings(Box::new(request))) {
                            Ok(()) => {
                                self.settings_saving = true;
                                e.error = None;
                                ctx.request_repaint();
                            }
                            Err(err) => e.error = Some(err),
                        }
                    }
                    Err(err) => e.error = Some(err),
                }
            }
        }
        self.backup_settings = Some(e);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    struct Temp(PathBuf);
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    fn fixture() -> (Temp, KinforgeApp, PathBuf, Config) {
        let dir = std::env::temp_dir().join(format!("kf-settings-ui-{}", PersonId::new()));
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("config.toml");
        let disk = Config {
            database_path: dir.join("default.db"),
            backup_on_open: false,
            backup_on_close: true,
            automatic_backup_minutes: 15,
            max_backups: 10,
            secondary_backup_dir: Some(dir.join("old-nas")),
            default_export_dir: Some(dir.join("exports")),
            log_level: "debug".into(),
        };
        disk.save(&path).unwrap();
        let mut active = disk.clone();
        active.database_path = dir.join("research.db");
        let mut ui = KinforgeApp::new();
        ui.startup_config = Some(path.clone());
        ui.app = Some(Application::open_desktop(active).unwrap());
        ui.backup_next_check = std::time::Instant::now() + std::time::Duration::from_secs(900);
        ui.backup_settings =
            Some(Editor::load(Some(path.clone()), &ui.app.as_ref().unwrap().config).unwrap());
        (Temp(dir), ui, path, disk)
    }
    fn frame(ctx: &egui::Context, ui: &mut KinforgeApp, events: Vec<egui::Event>) {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1200.0, 900.0),
            )),
            events,
            ..Default::default()
        };
        let _ = ctx.run_ui(input, |ctx| ui.backup_settings_window(ctx.ctx()));
    }
    fn click(ctx: &egui::Context, ui: &mut KinforgeApp, label: &str) {
        for _ in 0..4 {
            frame(ctx, ui, vec![]);
        }
        let pos = ACTION_RECTS.with(|r| r.borrow().get(label).expect("visible action").center());
        frame(ctx, ui, vec![egui::Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            frame(
                ctx,
                ui,
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
        }
    }
    fn wait(ui: &mut KinforgeApp) {
        let end = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while ui.backup_job.is_some() {
            ui.finish_backup_job();
            assert!(std::time::Instant::now() < end);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }

    #[test]
    fn settings_save_persists_only_policy_and_schedules_new_destination() {
        let (dir, mut ui, path, disk) = fixture();
        let ctx = egui::Context::default();
        let active = ui.app.as_ref().unwrap().config.database_path.clone();
        let e = ui.backup_settings.as_mut().unwrap();
        e.secondary = dir.0.join("new-nas").display().to_string();
        e.draft.max_backups = 5;
        e.draft.automatic_backup_minutes = 2;
        e.draft.backup_on_open = true;
        click(&ctx, &mut ui, "Save backup settings");
        assert!(ui.backup_job.is_none());
        assert!(ui.backup_settings.as_ref().unwrap().error.is_some());
        ui.backup_settings.as_mut().unwrap().confirmed = true;
        click(&ctx, &mut ui, "Save backup settings");
        assert!(ui.settings_saving);
        wait(&mut ui);
        assert!(ui.backup_settings.is_none(), "{}", ui.backup_status);
        let saved = Config::load(&path).unwrap();
        assert_eq!(saved.database_path, disk.database_path);
        assert_eq!(saved.log_level, disk.log_level);
        assert_eq!(saved.default_export_dir, disk.default_export_dir);
        assert_eq!(saved.max_backups, 5);
        assert_eq!(saved.automatic_backup_minutes, 2);
        assert!(saved.backup_on_open);
        assert_eq!(ui.app.as_ref().unwrap().config.database_path, active);
        assert_eq!(
            BackupPolicy::from_config(&saved),
            BackupPolicy::from_config(&ui.app.as_ref().unwrap().config)
        );
        assert!(ui.backup_on_open_pending);
        let _ = ctx.run_ui(egui::RawInput::default(), |ctx| {
            assert!(!ui.automatic_backup(ctx));
        });
        assert!(ui.backup_job.is_some());
        wait(&mut ui);
        assert!(ui.backup_error.is_none());
        assert!(ui
            .app
            .as_ref()
            .unwrap()
            .prepare_backup(false)
            .unwrap()
            .is_none());
        assert!(dir.0.join("new-nas").join("research.db").is_dir());
    }

    #[test]
    fn settings_cancel_stale_invalid_destination_and_lock_leave_policy_unchanged() {
        let (dir, mut ui, path, disk) = fixture();
        let ctx = egui::Context::default();
        ui.backup_settings.as_mut().unwrap().draft.max_backups = 20;
        click(&ctx, &mut ui, "Cancel settings");
        assert!(ui.backup_settings.is_none());
        assert_eq!(Config::load(&path).unwrap(), disk);
        ui.backup_settings =
            Some(Editor::load(Some(path.clone()), &ui.app.as_ref().unwrap().config).unwrap());
        let mut external = disk.clone();
        external.log_level = "info".into();
        external.save_checked(&path, Some(&disk)).unwrap();
        ui.backup_settings.as_mut().unwrap().draft.max_backups = 20;
        click(&ctx, &mut ui, "Save backup settings");
        wait(&mut ui);
        assert!(ui
            .backup_settings
            .as_ref()
            .unwrap()
            .error
            .as_ref()
            .unwrap()
            .contains("changed"));
        assert_eq!(Config::load(&path).unwrap(), external);
        assert_eq!(ui.app.as_ref().unwrap().config.max_backups, 10);
        click(&ctx, &mut ui, "Reload settings");
        let bad = dir.0.join("bad");
        std::fs::write(&bad, b"do not modify").unwrap();
        ui.backup_settings.as_mut().unwrap().secondary = bad.display().to_string();
        click(&ctx, &mut ui, "Save backup settings");
        wait(&mut ui);
        assert!(ui.backup_settings.as_ref().unwrap().error.is_some());
        assert_eq!(Config::load(&path).unwrap(), external);
        assert_eq!(std::fs::read(&bad).unwrap(), b"do not modify");
        click(&ctx, &mut ui, "Reload settings");
        ui.backup_settings.as_mut().unwrap().draft.max_backups = 20;
        let lock = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(dir.0.join("config.toml.lock"))
            .unwrap();
        lock.try_lock().unwrap();
        click(&ctx, &mut ui, "Save backup settings");
        wait(&mut ui);
        assert!(ui
            .backup_settings
            .as_ref()
            .unwrap()
            .error
            .as_ref()
            .unwrap()
            .contains("busy"));
        assert_eq!(Config::load(&path).unwrap(), external);
        assert_eq!(ui.app.as_ref().unwrap().config.max_backups, 10);
        drop(lock);
        click(&ctx, &mut ui, "Save backup settings");
        wait(&mut ui);
        assert!(ui.backup_settings.is_none());
        assert_eq!(Config::load(&path).unwrap().max_backups, 20);
    }

    #[test]
    fn settings_disable_requires_confirmation_and_close_uses_new_policy() {
        let (_dir, mut ui, path, _disk) = fixture();
        let ctx = egui::Context::default();
        let e = ui.backup_settings.as_mut().unwrap();
        e.draft.automatic_backup_minutes = 0;
        e.draft.backup_on_close = false;
        e.enabled = false;
        assert!(e.request(&ui.app.as_ref().unwrap().config).is_err());
        e.confirmed = true;
        click(&ctx, &mut ui, "Save backup settings");
        wait(&mut ui);
        assert!(ui.backup_settings.is_none());
        let saved = Config::load(&path).unwrap();
        assert_eq!(saved.automatic_backup_minutes, 0);
        assert!(!saved.backup_on_close);
        assert!(saved.secondary_backup_dir.is_none());
        assert!(ui.backup_on_open_pending);
        let _ = ctx.run_ui(egui::RawInput::default(), |ctx| {
            ui.automatic_backup(ctx);
        });
        wait(&mut ui);
        ui.app
            .as_ref()
            .unwrap()
            .add_person(Some("Changed"), None, Sex::Unknown, None)
            .unwrap();
        ui.backup_next_check = std::time::Instant::now();
        let _ = ctx.run_ui(egui::RawInput::default(), |ctx| {
            assert!(!ui.automatic_backup(ctx));
        });
        assert!(ui.backup_job.is_none());
        let mut input = egui::RawInput::default();
        input
            .viewports
            .get_mut(&egui::ViewportId::ROOT)
            .unwrap()
            .events
            .push(egui::ViewportEvent::Close);
        let out = ctx.run_ui(input, |ctx| {
            assert!(ui.automatic_backup(ctx));
        });
        assert!(!out
            .viewport_output
            .get(&egui::ViewportId::ROOT)
            .unwrap()
            .commands
            .contains(&egui::ViewportCommand::CancelClose));
        assert!(ui.backup_job.is_none());
    }
}
