//! Desktop media workspace. Originals are never launched automatically.
use super::*;
use std::path::Path;

type Target=(MediaEntityType,String);
#[derive(Default)]
pub(super) struct Library{
    search:String,
    selected:Option<MediaId>,
    filter:Option<Target>,
    editor:Option<Editor>,
    attachment:Option<Attachment>,
    deletion:Option<Deletion>,
    detach:Option<MediaLink>,
    preserve:Option<(Media,String)>,
    extract:Option<(MediaId,String)>,
}
struct Editor{original:Option<Media>,draft:Media,copy_original:bool,file:String,target:Option<Target>}
struct Attachment{media:MediaId,kind:MediaEntityType,id:String,search:String}
struct Deletion{media:Media,links:Vec<MediaLink>,original:bool,confirmed:bool}

fn label(app:&Application,target:&Target)->String{
    let (kind,id)=target;
    let name=match kind{
        MediaEntityType::Person=>PersonId::from_str(id).ok().and_then(|id|app.get_person(&id).ok()).map(|p|p.display_name()),
        MediaEntityType::Source=>SourceId::from_str(id).ok().and_then(|id|app.get_source(&id).ok()).map(|s|s.title),
        MediaEntityType::Event=>EventId::from_str(id).ok().and_then(|id|app.get_event(&id).ok()).map(|e|{
            let person=app.get_person(&e.person_id).map(|p|p.display_name()).unwrap_or_else(|_|e.person_id.to_string());
            format!("{person} — {} {}",e.event_type,e.date.map(|d|d.to_string()).unwrap_or_default())
        }),
    };
    format!("{kind}: {} [{}]",name.unwrap_or_else(||"Missing or unreadable record".into()),id)
}
fn candidates(app:&Application,kind:&MediaEntityType)->kinforge_core::KinforgeResult<Vec<Target>>{
    Ok(match kind{
        MediaEntityType::Person=>app.list_people()?.into_iter().map(|p|(kind.clone(),p.id.as_str())).collect(),
        MediaEntityType::Source=>app.list_sources()?.into_iter().map(|s|(kind.clone(),s.id.as_str())).collect(),
        MediaEntityType::Event=>{
            let mut targets=Vec::new();
            for p in app.list_people()?{for e in app.list_events_for_person(&p.id)?{targets.push((kind.clone(),e.id.as_str()));}}
            targets
        }
    })
}
fn error(ui:&mut egui::Ui,msg:impl ToString){ui.colored_label(egui::Color32::RED,msg.to_string());}
fn path_field(ui:&mut egui::Ui,title:&str,path:&mut String){
    ui.label(title);
    ui.text_edit_singleline(path);
    ui.label("Paste a full file path.");
}
impl Library{
    pub(super) fn scope(&mut self,kind:MediaEntityType,id:String){
        self.filter=Some((kind,id));self.selected=None;self.search.clear();
    }
    fn new_editor(&mut self,copy_original:bool){
        self.editor=Some(Editor{original:None,draft:Media::new("",MediaType::Document),
            copy_original,file:String::new(),target:self.filter.clone()});
    }
    pub(super) fn show(&mut self,ctx:&egui::Context,app:Option<&Application>,status:&mut String){
        let Some(app)=app else{return;};
        let records=match &self.filter{
            Some((MediaEntityType::Person,id))=>PersonId::from_str(id).map_err(|e|kinforge_core::KinforgeError::Validation(e.to_string())).and_then(|id|app.list_media_for_person(&id)),
            Some((MediaEntityType::Event,id))=>EventId::from_str(id).map_err(|e|kinforge_core::KinforgeError::Validation(e.to_string())).and_then(|id|app.list_media_for_event(&id)),
            Some((MediaEntityType::Source,id))=>SourceId::from_str(id).map_err(|e|kinforge_core::KinforgeError::Validation(e.to_string())).and_then(|id|app.list_media_for_source(&id)),
            None=>app.list_media(),
        };
        let records=match records{Ok(v)=>v,Err(e)=>{*status=e.to_string();return;}};
        let originals=match app.list_original_info(){Ok(v)=>v,Err(e)=>{*status=e.to_string();return;}};
        egui::SidePanel::left("media_list").resizable(true).default_width(310.0).show(ctx,|ui|{
            ui.heading("Media library");
            if let Some(target)=&self.filter{ui.label(label(app,target));if ui.button("Show all media").clicked(){self.filter=None;self.selected=None;}}
            ui.label("Search title, description, date or filename");
            ui.text_edit_singleline(&mut self.search);
            if ui.button("Preserve original").clicked()&&self.editor.is_none(){self.new_editor(true);}
            if ui.button("Add reference").clicked()&&self.editor.is_none(){self.new_editor(false);}
            ui.separator();
            let query=self.search.to_lowercase();
            egui::ScrollArea::vertical().show(ui,|ui|{
                for m in &records{
                    let original=originals.iter().find(|o|o.media_id==m.id);
                    let hay=format!("{} {} {} {} {} {}",m.title,m.description.as_deref().unwrap_or(""),m.date.as_deref().unwrap_or(""),m.path.as_deref().unwrap_or(""),m.url.as_deref().unwrap_or(""),original.map(|o|o.filename.as_str()).unwrap_or("")).to_lowercase();
                    if !hay.contains(&query){continue;}
                    ui.push_id(m.id.to_string(),|ui|{
                        let title=format!("{} · {}",m.title,if original.is_some(){"Original"}else{"Reference"});
                        if ui.selectable_label(self.selected.as_ref()==Some(&m.id),title).clicked(){self.selected=Some(m.id.clone());}
                    });
                }
            });
        });
        egui::CentralPanel::default().show(ctx,|ui|{
            egui::ScrollArea::vertical().show(ui,|ui|{
                let Some(id)=self.selected.clone() else{ui.heading("Documents and photographs");ui.label("Preserve an original or add a reference, then attach it to any person, event or source.");return;};
                let m=match app.get_media(&id){Ok(m)=>m,Err(e)=>{error(ui,e);return;}};
                let links=match app.list_media_links_for_media(&id){Ok(v)=>v,Err(e)=>{error(ui,e);return;}};
                let original=originals.iter().find(|o|o.media_id==id);
                ui.heading(&m.title);
                ui.label(format!("{} · {}",m.media_type,m.date.as_deref().unwrap_or("Date not recorded")));
                if let Some(desc)=&m.description{ui.label(desc);}
                if let Some(path)=&m.path{ui.label(format!("External path: {path}"));}
                if let Some(url)=&m.url{ui.label(format!("External URL: {url}"));}
                ui.horizontal(|ui|{
                    if ui.button("Edit metadata").clicked()&&self.editor.is_none(){self.editor=Some(Editor{original:Some(m.clone()),draft:m.clone(),copy_original:false,file:String::new(),target:None});}
                    if ui.button("Delete media").clicked()&&self.deletion.is_none(){self.deletion=Some(Deletion{media:m.clone(),links:links.clone(),original:original.is_some(),confirmed:false});}
                });
                ui.separator();ui.heading("Original file");
                if let Some(info)=original{
                    ui.label(format!("{} · {} bytes",info.filename,info.size_bytes));ui.label(format!("SHA-256: {}",info.sha256));
                    ui.horizontal(|ui|{
                        if ui.button("Verify original").clicked(){*status=match app.verify_original(&id){Ok(())=>"Original checksum verified.".into(),Err(e)=>e.to_string()};}
                        if ui.button("Extract verified original").clicked()&&self.extract.is_none(){self.extract=Some((id.clone(),String::new()));}
                    });
                }else{
                    ui.label("Reference only — original bytes are not stored in Kinforge.");
                    if ui.button("Preserve file for this record").clicked()&&self.preserve.is_none(){self.preserve=Some((m.clone(),String::new()));}
                }
                ui.separator();ui.heading("Attachments");
                if ui.button("Attach to record").clicked()&&self.attachment.is_none(){
                    self.attachment=Some(Attachment{media:id.clone(),kind:MediaEntityType::Person,id:String::new(),search:String::new()});
                }
                if let Some(target)=&self.filter{
                    if !links.iter().any(|l|l.entity_type==target.0&&l.entity_id==target.1)&&ui.button("Attach to current record").clicked(){
                        *status=match app.attach_media(&id,target.0.clone(),&target.1){Ok(_)=>"Attachment saved.".into(),Err(e)=>e.to_string()};
                    }
                }
                for link in links{
                    ui.push_id(link.id.to_string(),|ui|{ui.horizontal_wrapped(|ui|{
                        ui.label(label(app,&(link.entity_type.clone(),link.entity_id.clone())));
                        if ui.button("Detach").clicked()&&self.detach.is_none(){self.detach=Some(link.clone());}
                    });});
                }
            });
        });
    }

    pub(super) fn windows(&mut self,ctx:&egui::Context,app:Option<&Application>,status:&mut String){
        let Some(app)=app else{return;};
        if let Some(mut e)=self.editor.take(){
            let(mut open,mut save,mut cancel)=(true,false,false);
            egui::Window::new("Media details").open(&mut open).show(ctx,|ui|{
                egui::ScrollArea::vertical().max_height(460.0).show(ui,|ui|{
                    ui.label("Title");ui.text_edit_singleline(&mut e.draft.title);
                    egui::ComboBox::from_id_salt("media_type").selected_text(e.draft.media_type.to_string()).show_ui(ui,|ui|{
                        for kind in [MediaType::Document,MediaType::Photo,MediaType::Audio,MediaType::Video,MediaType::Other]{ui.selectable_value(&mut e.draft.media_type,kind.clone(),kind.to_string());}
                    });
                    edit_optional(ui,"Historical date (as recorded)",&mut e.draft.date,false);
                    edit_optional(ui,"Description / transcription",&mut e.draft.description,true);
                    edit_optional(ui,"External path (reference only)",&mut e.draft.path,false);
                    edit_optional(ui,"External URL (reference only)",&mut e.draft.url,false);
                    if e.original.is_none(){
                        ui.checkbox(&mut e.copy_original,"Preserve original bytes");
                        if e.copy_original{path_field(ui,"Existing original file (maximum 32 MiB)",&mut e.file);}
                        if let Some(t)=&e.target{ui.label(format!("Attach to {}",label(app,t)));}
                    }
                });
                ui.horizontal(|ui|{save=tracked_action(ui,"Save media").clicked();cancel=tracked_action(ui,"Cancel media").clicked();});
            });
            if save{
                let result=match &e.original{
                    Some(before)=>app.update_media_checked(before,e.draft.clone()),
                    None if e.copy_original=>app.preserve_media(e.draft.clone(),Path::new(e.file.trim()),e.target.clone()),
                    None=>app.create_media(e.draft.clone(),e.target.clone()),
                };
                match result{Ok(m)=>{self.selected=Some(m.id);*status="Media saved.".into();},Err(err)=>{*status=err.to_string();self.editor=Some(e);}}
            }else if open&&!cancel{self.editor=Some(e);}
        }
        if let Some(mut a)=self.attachment.take(){
            let(mut open,mut save,mut cancel)=(true,false,false);
            egui::Window::new("Attach media").open(&mut open).show(ctx,|ui|{
                let before=a.kind.clone();
                egui::ComboBox::from_id_salt("attachment_kind").selected_text(a.kind.to_string()).show_ui(ui,|ui|{
                    for kind in [MediaEntityType::Person,MediaEntityType::Event,MediaEntityType::Source]{ui.selectable_value(&mut a.kind,kind.clone(),kind.to_string());}
                });
                if before!=a.kind{a.id.clear();}
                ui.label("Find record");ui.text_edit_singleline(&mut a.search);
                match candidates(app,&a.kind){
                    Ok(targets)=>{egui::ScrollArea::vertical().max_height(260.0).show(ui,|ui|{
                        for t in targets{let name=label(app,&t);if name.to_lowercase().contains(&a.search.to_lowercase()){ui.selectable_value(&mut a.id,t.1,name);}}
                    });}
                    Err(e)=>error(ui,e),
                }
                ui.horizontal(|ui|{save=tracked_action(ui,"Save attachment").clicked();cancel=tracked_action(ui,"Cancel attachment").clicked();});
            });
            if save{
                if a.id.is_empty(){*status="Select a record first.".into();self.attachment=Some(a);}
                else{match app.attach_media(&a.media,a.kind.clone(),&a.id){Ok(_)=>*status="Attachment saved.".into(),Err(e)=>{*status=e.to_string();self.attachment=Some(a);}}}
            }else if open&&!cancel{self.attachment=Some(a);}
        }
        if let Some(mut d)=self.deletion.take(){
            let(mut open,mut save,mut cancel)=(true,false,false);
            egui::Window::new("Confirm media deletion").open(&mut open).show(ctx,|ui|{
                ui.label(format!("Delete '{}' and {} attachment(s)?",d.media.title,d.links.len()));
                if d.original{ui.label("The stored original will be removed from the live tree. A protected recovery point is required.");}
                ui.label("External files are never deleted.");
                ui.checkbox(&mut d.confirmed,"I have reviewed this deletion");
                ui.horizontal(|ui|{save=tracked_action(ui,"Confirm delete media").clicked()&&d.confirmed;cancel=tracked_action(ui,"Cancel deletion").clicked();});
            });
            if save{match app.delete_media_checked(&d.media,&d.links){Ok(())=>{self.selected=None;*status="Media deleted; external files untouched.".into();},Err(e)=>{*status=e.to_string();self.deletion=Some(d);}}}
            else if open&&!cancel{self.deletion=Some(d);}
        }
        if let Some(link)=self.detach.take(){
            let(mut open,mut save,mut cancel)=(true,false,false);
            egui::Window::new("Confirm attachment removal").open(&mut open).show(ctx,|ui|{
                ui.label(label(app,&(link.entity_type.clone(),link.entity_id.clone())));
                ui.label("Only the link is removed. The media and original remain in the library.");
                ui.horizontal(|ui|{save=tracked_action(ui,"Confirm detach").clicked();cancel=tracked_action(ui,"Cancel detach").clicked();});
            });
            if save{match app.detach_media_checked(&link){Ok(())=>*status="Attachment removed.".into(),Err(e)=>{*status=e.to_string();self.detach=Some(link);}}}
            else if open&&!cancel{self.detach=Some(link);}
        }
        if let Some((m,mut path))=self.preserve.take(){
            let(mut open,mut save,mut cancel)=(true,false,false);
            egui::Window::new("Preserve existing media original").open(&mut open).show(ctx,|ui|{
                ui.label(&m.title);path_field(ui,"Existing original file (maximum 32 MiB)",&mut path);
                ui.horizontal(|ui|{save=tracked_action(ui,"Preserve file").clicked();cancel=tracked_action(ui,"Cancel preserve").clicked();});
            });
            if save{match app.preserve_existing_media(&m,Path::new(path.trim())){Ok(())=>*status="Original preserved and verified.".into(),Err(e)=>{*status=e.to_string();self.preserve=Some((m,path));}}}
            else if open&&!cancel{self.preserve=Some((m,path));}
        }
        if let Some((id,mut path))=self.extract.take(){
            let(mut open,mut save,mut cancel)=(true,false,false);
            egui::Window::new("Extract media original").open(&mut open).show(ctx,|ui|{
                path_field(ui,"New output file (never overwrites)",&mut path);
                ui.horizontal(|ui|{save=tracked_action(ui,"Extract file").clicked();cancel=tracked_action(ui,"Cancel extraction").clicked();});
            });
            if save{match app.extract_original(&id,Path::new(path.trim())){Ok(())=>*status="Verified original extracted.".into(),Err(e)=>{*status=e.to_string();self.extract=Some((id,path));}}}
            else if open&&!cancel{self.extract=Some((id,path));}
        }
    }
}
