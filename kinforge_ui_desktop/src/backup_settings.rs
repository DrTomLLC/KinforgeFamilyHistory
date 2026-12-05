//! Checked configuration edits. The worker probes the destination before
//! saving, and never modifies the active database path or unrelated settings.
use super::*;
use kinforge_config::BackupPolicy;

pub(super) struct Editor{
    path:PathBuf,expected:Option<Config>,draft:BackupPolicy,active:BackupPolicy,
    secondary:String,enabled:bool,confirmed:bool,pub(super) error:Option<String>,
}
pub(super) struct SaveRequest{
    path:PathBuf,expected:Option<Config>,disk:Config,database:PathBuf,policy:BackupPolicy,
}
impl SaveRequest{
    pub(super) fn execute(self)->Result<BackupPolicy,kinforge_core::KinforgeError>{
        Application::validate_backup_policy(&self.database,&self.policy)?;
        self.disk.save_checked(&self.path,self.expected.as_ref())?;
        Ok(self.policy)
    }
}
impl Editor{
    pub(super) fn load(path:Option<PathBuf>,active:&Config)->Result<Self,String>{
        let path=path.ok_or_else(||"Cannot locate configuration file".to_string())?;
        let expected=Config::load_optional(&path).map_err(|e|e.to_string())?;
        let current=BackupPolicy::from_config(active);
        let draft=expected.as_ref().map(BackupPolicy::from_config).unwrap_or_else(||current.clone());
        let enabled=draft.secondary_backup_dir.is_some();
        let secondary=draft.secondary_backup_dir.as_ref().map(|p|p.display().to_string()).unwrap_or_default();
        Ok(Self{path,expected,draft,active:current,secondary,enabled,confirmed:false,error:None})
    }
    fn policy(&self)->BackupPolicy{
        let mut p=self.draft.clone();
        p.secondary_backup_dir=if self.enabled{Some(PathBuf::from(self.secondary.trim()))}else{None};p
    }
    fn weakens(&self)->bool{
        let p=self.policy();
        p.reduces_protection(&self.active)||self.expected.as_ref().is_some_and(|cfg|p.reduces_protection(&BackupPolicy::from_config(cfg)))
    }
    fn request(&self,active:&Config)->Result<SaveRequest,String>{
        let policy=self.policy();
        if self.weakens()&&!self.confirmed{return Err("Confirm the reduction in backup protection before saving.".into());}
        if self.enabled&&self.secondary.trim().is_empty(){return Err("Enter a secondary backup directory.".into());}
        let mut disk=self.expected.clone().unwrap_or_default();
        // In a new configuration persist the normal default database path,
        // not a one-off --db override or a manually opened research tree.
        policy.apply(&mut disk);disk.validate().map_err(|e|e.to_string())?;
        Ok(SaveRequest{path:self.path.clone(),expected:self.expected.clone(),disk,database:active.database_path.clone(),policy})
    }
}
impl KinforgeApp{
    pub(super) fn backup_settings_window(&mut self,ctx:&egui::Context){
        let Some(mut e)=self.backup_settings.take()else{return;};
        let Some(app)=&self.app else{return;};
        let mut open=true;let(mut save,mut cancel,mut reload)=(false,false,false);
        egui::Window::new("Edit backup settings").id(egui::Id::new("backup_settings_editor")).open(&mut open).default_width(620.0).show(ctx,|ui|{
            ui.label(format!("Configuration: {}",e.path.display()));
            ui.label(format!("Active database: {}",app.config.database_path.display()));
            ui.label("Settings apply to this session and future sessions using this configuration file.");
            if BackupPolicy::from_config(&app.config)!=e.draft&&e.expected.as_ref().is_some_and(|cfg|BackupPolicy::from_config(cfg)!=e.active){
                ui.colored_label(egui::Color32::YELLOW,"Saved configuration differs from the active session; review the values before applying.");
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
                if e.weakens(){ui.colored_label(egui::Color32::YELLOW,"This change reduces backup protection.");ui.checkbox(&mut e.confirmed,"I understand and approve the reduction.");}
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
        if self.settings_saving{self.backup_settings=Some(e);return;}
        if cancel||!open{return;}
        if reload{match Editor::load(Some(e.path.clone()),&app.config){Ok(v)=>e=v,Err(err)=>e.error=Some(err)}}
        if save{
            if self.backup_job.is_some(){e.error=Some("Wait for the active backup to finish.".into());}
            else{match e.request(&app.config){
                Ok(request)=>match self.start_backup_job(BackupWork::Settings(request)){
                    Ok(())=>{self.settings_saving=true;e.error=None;ctx.request_repaint();}
                    Err(err)=>e.error=Some(err),
                },
                Err(err)=>e.error=Some(err),
            }}
        }
        self.backup_settings=Some(e);
    }
}
