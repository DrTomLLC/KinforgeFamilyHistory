use super::*;
use kinforge_core::KinforgeResult;

#[derive(Default)]
pub(super) struct Workspace {
    open: bool,
    editor: Option<Editor>,
    error: Option<String>,
}
struct Editor {
    original: Option<ResearchCase>,
    case: ResearchCase,
    draft: ProofRevision,
    view_revision: Option<usize>,
    extra_source: Option<SourceId>,
}
fn snapshot(
    app: &Application,
    person: &PersonId,
    question: &str,
) -> KinforgeResult<(Vec<EvidenceClaim>, Vec<Source>)> {
    app.database().atomic(|| {
        app.database().get_person(person)?;
        let claims: Vec<_> = app
            .list_claims()?
            .into_iter()
            .filter(|c| &c.person_id == person && question_key(&c.field) == question_key(question))
            .collect();
        let sources = app
            .list_sources()?
            .into_iter()
            .filter(|s| claims.iter().any(|c| c.source_id == s.id))
            .collect();
        Ok((claims, sources))
    })
}
impl Editor {
    fn new(app: &Application, person: PersonId, question: String) -> KinforgeResult<Self> {
        let (claims, sources) = snapshot(app, &person, &question)?;
        let case = ResearchCase::new(person, question);
        Ok(Self {
            original: None,
            case,
            draft: ProofRevision::new(claims, sources),
            view_revision: None,
            extra_source: None,
        })
    }
    fn existing(case: ResearchCase) -> Self {
        let mut draft = case.revisions.last().expect("validated case").clone();
        draft.recorded_at = kinforge_core::calendar::local_task_timestamp();
        draft.change_reason.clear();
        Self {
            original: Some(case.clone()),
            case,
            draft,
            view_revision: None,
            extra_source: None,
        }
    }
    fn save(&mut self, app: &Application) -> KinforgeResult<()> {
        self.draft.recorded_at = kinforge_core::calendar::local_task_timestamp();
        let next = if let Some(original) = &self.original {
            app.database()
                .append_research_revision(original, self.draft.clone())?
        } else {
            let mut next = self.case.clone();
            next.revisions.push(self.draft.clone());
            app.database().insert_research_case(&next)?;
            next
        };
        *self = Self::existing(next);
        Ok(())
    }
}
fn text_field(ui: &mut egui::Ui, title: &str, value: &mut String) {
    ui.label(title);
    ui.add(
        egui::TextEdit::multiline(value)
            .desired_width(f32::INFINITY)
            .desired_rows(3),
    );
}
fn source_label(sources: &[Source], id: &SourceId) -> String {
    sources
        .iter()
        .find(|s| &s.id == id)
        .map(|s| s.title.clone())
        .unwrap_or_else(|| "Missing source snapshot".into())
}
fn source_picker(ui: &mut egui::Ui, sources: &[Source], id: &mut SourceId, salt: &str) {
    egui::ComboBox::from_id_salt(salt)
        .selected_text(source_label(sources, id))
        .show_ui(ui, |ui| {
            for s in sources {
                ui.selectable_value(id, s.id.clone(), &s.title);
            }
        });
}
fn proof_sections(ui: &mut egui::Ui, r: &mut ProofRevision) {
    text_field(
        ui,
        "Reasonably exhaustive research — searches, gaps and negative results",
        &mut r.search_coverage,
    );
    text_field(ui, "Citation review", &mut r.citation_review);
    text_field(ui, "Analysis and correlation", &mut r.correlation);
    text_field(ui, "Conflict resolution", &mut r.conflict_resolution);
    text_field(
        ui,
        "Written conclusion (researcher-authored, not certified)",
        &mut r.conclusion,
    );
}
fn claim_label(c: &EvidenceClaim) -> String {
    format!(
        "{} | {} | {}",
        c.proposed_value,
        c.status,
        c.locator.as_deref().unwrap_or("No locator")
    )
}
fn hypothesis_links(ui: &mut egui::Ui, h: &mut Hypothesis, claims: &[EvidenceClaim]) {
    for c in claims {
        let mut stance = if h.supporting.contains(&c.id) {
            1
        } else if h.opposing.contains(&c.id) {
            2
        } else {
            0
        };
        let prior = stance;
        ui.push_id(c.id.as_str(), |ui| {
            ui.label(claim_label(c));
            ui.horizontal_wrapped(|ui| {
                ui.selectable_value(&mut stance, 0, "Not linked");
                ui.selectable_value(&mut stance, 1, "Supports");
                ui.selectable_value(&mut stance, 2, "Opposes");
            });
        });
        if stance != prior {
            h.supporting.retain(|id| id != &c.id);
            h.opposing.retain(|id| id != &c.id);
            if stance == 1 {
                h.supporting.push(c.id.clone());
            } else if stance == 2 {
                h.opposing.push(c.id.clone());
            }
        }
    }
    if ui.button("Remove unavailable assertion links").clicked() {
        h.supporting.retain(|id| claims.iter().any(|c| &c.id == id));
        h.opposing.retain(|id| claims.iter().any(|c| &c.id == id));
    }
}
fn edit_revision(ui: &mut egui::Ui, r: &mut ProofRevision) {
    text_field(ui, "Reason for this revision", &mut r.change_reason);
    ui.collapsing(
        format!("Evidence snapshot ({} assertions)", r.claims.len()),
        |ui| {
            for c in &r.claims {
                ui.separator();
                ui.label(claim_label(c));
                ui.label(source_label(&r.sources, &c.source_id));
                if let Some(t) = &c.transcription {
                    ui.label(t);
                }
                if let Some(t) = &c.translation {
                    ui.label(t);
                }
            }
        },
    );
    ui.collapsing("Competing hypotheses", |ui| {
        if ui.button("Add hypothesis").clicked() {
            r.hypotheses.push(Hypothesis {
                statement: String::new(),
                status: HypothesisStatus::Open,
                rationale: String::new(),
                supporting: Vec::new(),
                opposing: Vec::new(),
            });
        }
        let mut remove = None;
        for (i, h) in r.hypotheses.iter_mut().enumerate() {
            ui.push_id(i, |ui| {
                ui.separator();
                ui.text_edit_singleline(&mut h.statement);
                ui.horizontal_wrapped(|ui| {
                    for (value, label) in [
                        (HypothesisStatus::Open, "Open"),
                        (HypothesisStatus::Supported, "Supported"),
                        (HypothesisStatus::Rejected, "Rejected"),
                    ] {
                        ui.selectable_value(&mut h.status, value, label);
                    }
                    if ui.small_button("Remove from draft").clicked() {
                        remove = Some(i);
                    }
                });
                text_field(ui, "Reasoning", &mut h.rationale);
                ui.collapsing("Assertion links", |ui| hypothesis_links(ui, h, &r.claims));
            });
        }
        if let Some(i) = remove {
            r.hypotheses.remove(i);
        }
    });
    ui.collapsing("Source lineage and independence",|ui|{
        ui.small("Source A derived from B is directional. Independence is a reviewed assertion, not inferred from distinct record IDs. Unknown pairs remain unassessed.");
        if r.sources.len()>=2 && ui.button("Add source assessment").clicked(){
            r.lineage.push(SourceLineage{source:r.sources[0].id.clone(),other:r.sources[1].id.clone(),kind:LineageKind::Unresolved,rationale:String::new()});
        }
        let mut remove=None;
        for (i,l) in r.lineage.iter_mut().enumerate(){
            ui.push_id(i,|ui|{
                ui.separator();
                ui.label("Source A");source_picker(ui,&r.sources,&mut l.source,"a");
                ui.horizontal_wrapped(|ui|{for (v,t) in [(LineageKind::DerivedFrom,"Derived from"),(LineageKind::Independent,"Independent of"),(LineageKind::Unresolved,"Unresolved relation to")]{ui.selectable_value(&mut l.kind,v,t);}});
                ui.label("Source B");source_picker(ui,&r.sources,&mut l.other,"b");
                text_field(ui,"Assessment rationale",&mut l.rationale);
                if ui.small_button("Remove from draft").clicked(){remove=Some(i);}
            });
        }
        if let Some(i)=remove{r.lineage.remove(i);}
    });
    ui.collapsing("Proof narrative and research coverage", |ui| {
        proof_sections(ui, r)
    });
}
impl Workspace {
    pub(super) fn blocks_workspace_shortcuts(&self) -> bool {
        self.open || self.editor.is_some()
    }
    pub(super) fn open(&mut self) {
        self.open = true;
    }
    pub(super) fn for_question(&mut self, app: &Application, person: PersonId, question: String) {
        self.open = true;
        if self.editor.is_some() {
            self.error = Some(
                "Finish or discard the open research draft before opening another case.".into(),
            );
            return;
        }
        match Editor::new(app, person, question) {
            Ok(e) => {
                self.editor = Some(e);
                self.error = None;
            }
            Err(e) => self.error = Some(e.to_string()),
        }
    }
    pub(super) fn show(&mut self, ctx: &egui::Context, app: Option<&Application>) {
        if !self.open {
            return;
        }
        let Some(app) = app else {
            return;
        };
        let mut open = self.open;
        egui::Window::new("Research cases and proof revisions").open(&mut open).default_size([880.,760.]).show(ctx,|ui|{
            if let Some(e)=&self.error{ui.colored_label(egui::Color32::LIGHT_RED,e);}
            if self.editor.is_none(){
                ui.label("Open a saved research case or create a new case from an evidence comparison.");
                match app.database().list_research_cases(){
                    Ok(cases)=>{
                        egui::ScrollArea::vertical().max_height(600.).show(ui,|ui|{
                            for c in cases{
                                let person=app.database().get_person(&c.person_id).map(|p|p.display_name()).unwrap_or_else(|_|"Unavailable person".into());
                                if ui.button(format!("{} / {} — {} revisions",person,c.question,c.revisions.len())).clicked(){self.editor=Some(Editor::existing(c));self.error=None;break;}
                            }
                        });
                    }
                    Err(e)=>{ui.colored_label(egui::Color32::LIGHT_RED,e.to_string());}
                }
                return;
            }
            let editor=self.editor.as_mut().unwrap();
            ui.heading(&editor.case.question);
            ui.label(format!("{} saved revision(s). Past revisions are retained unchanged.",editor.case.revisions.len()));
            let mut discard=false;
            ui.horizontal_wrapped(|ui|{
                if ui.button("Discard draft / return to cases").clicked(){discard=true;}
                if ui.add_enabled(editor.view_revision.is_none(),egui::Button::new("Refresh current evidence snapshot")).clicked(){
                    match snapshot(app,&editor.case.person_id,&editor.case.question){
                        Ok((claims,sources))=>{
                            editor.draft.claims=claims; for source in sources { if let Some(old)=editor.draft.sources.iter_mut().find(|s|s.id==source.id){*old=source;}else{editor.draft.sources.push(source);} }
                            self.error=Some("Snapshot refreshed. Review prior hypothesis links and source assessments; remove unavailable links explicitly. Prior saved revisions are unchanged.".into());
                        }
                        Err(e)=>self.error=Some(e.to_string())
                    }
                }
                if ui.add_enabled(editor.view_revision.is_none(),egui::Button::new("Save new revision")).clicked(){
                    match editor.save(app){Ok(())=>self.error=None,Err(e)=>self.error=Some(e.to_string())}
                }
            });
            if discard{self.editor=None;self.error=None;return;}
            let previous=editor.case.revisions.len();
            egui::ComboBox::from_id_salt("proof_revision").selected_text(editor.view_revision.map(|i|format!("Saved revision {}",i+1)).unwrap_or_else(||"Working draft".into())).show_ui(ui,|ui|{
                ui.selectable_value(&mut editor.view_revision,None,"Working draft");
                for i in 0..previous{ui.selectable_value(&mut editor.view_revision,Some(i),format!("Revision {} — {}",i+1,editor.case.revisions[i].recorded_at));}
            });
            egui::ScrollArea::vertical().max_height(640.).show(ui,|ui|{
                if let Some(i)=editor.view_revision{
                    if let Some(saved)=editor.case.revisions.get(i){
                        let mut copy=saved.clone();
                        ui.label("Read-only historical revision");
                        ui.add_enabled_ui(false,|ui|edit_revision(ui,&mut copy));
                        if ui.button("Copy complete revision JSON").clicked(){
                            if let Ok(json)=serde_json::to_string_pretty(saved){ui.ctx().copy_text(json);}
                        }
                    }
                }else{
                    ui.collapsing("Additional source records for lineage",|ui|{
                        ui.small("Add explicitly related source records even if they have no assertion for this question. Earlier source snapshots remain available when refreshing assertions.");
                        match app.list_sources(){
                            Ok(sources)=>{
                                egui::ComboBox::from_id_salt("extra-source").selected_text(editor.extra_source.as_ref().map(|id|source_label(&sources,id)).unwrap_or_else(||"Select source".into())).show_ui(ui,|ui|{
                                    for s in sources.iter().filter(|s|!editor.draft.sources.iter().any(|old|old.id==s.id)){ui.selectable_value(&mut editor.extra_source,Some(s.id.clone()),&s.title);}
                                });
                                if ui.button("Include selected source").clicked(){
                                    if let Some(s)=sources.into_iter().find(|s|Some(&s.id)==editor.extra_source.as_ref()&&!editor.draft.sources.iter().any(|old|old.id==s.id)){editor.draft.sources.push(s);editor.extra_source=None;}
                                }
                            }
                            Err(e)=>{ui.label(e.to_string());}
                        }
                    });
                    edit_revision(ui,&mut editor.draft);
                }
            });
        });
        self.open = open;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn editor_saves_independent_hypotheses_and_refresh_preserves_saved_revisions() {
        let app = Application::open_in_memory().unwrap();
        let p = app
            .add_person(Some("Example"), None, Sex::Unknown, None)
            .unwrap();
        let s = app
            .add_source("Register", None, None, None, None, None)
            .unwrap();
        let mut c = EvidenceClaim::new(p.id.clone(), s.id.clone());
        c.field = "Mother".into();
        c.proposed_value = "Reading A".into();
        let c = app.create_claim(c).unwrap();
        let mut e = Editor::new(&app, p.id.clone(), "Mother".into()).unwrap();
        assert!(e.save(&app).is_err());
        e.draft.change_reason = "Initial examination".into();
        e.draft.hypotheses.push(Hypothesis {
            statement: "A".into(),
            status: HypothesisStatus::Open,
            rationale: "Needs another record".into(),
            supporting: vec![c.id.clone()],
            opposing: vec![],
        });
        e.save(&app).unwrap();
        let saved = e.case.revisions[0].clone();
        let mut stale = Editor::existing(e.case.clone());
        e.draft.change_reason = "Second review".into();
        e.draft.correlation = "Contrary evidence retained".into();
        e.save(&app).unwrap();
        stale.draft.change_reason = "Outdated draft".into();
        assert!(stale.save(&app).is_err());
        assert_eq!(
            app.database().list_research_cases().unwrap()[0].revisions[0],
            saved
        );
        assert_eq!(app.list_claims().unwrap(), vec![c]);
        assert_eq!(e.case.revisions.len(), 2);
        assert!(e.draft.change_reason.is_empty());
    }
}
