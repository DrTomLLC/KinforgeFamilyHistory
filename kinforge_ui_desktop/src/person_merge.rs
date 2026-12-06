use super::*;
use kinforge_app::{MergeReview, MergeSide};

pub(super) struct Dialog {
    target: PersonId,
    source: Option<PersonId>,
    search: String,
    only_suggested: bool,
    review: Option<MergeReview>,
    confirmed: bool,
    error: Option<String>,
}
impl Dialog {
    pub(super) fn new(target: PersonId) -> Self {
        Self {
            target,
            source: None,
            search: String::new(),
            only_suggested: true,
            review: None,
            confirmed: false,
            error: None,
        }
    }
}
fn side(ui: &mut egui::Ui, app: &Application, side: &MergeSide) {
    ui.heading(side.person.display_name());
    ui.label(side.person.id.to_string());
    ui.label(side.person.sex.to_string());
    for n in &side.person.names {
        ui.label(format!("{} ({})", n.full_name(), n.name_type));
    }
    if let Some(n) = &side.person.notes {
        ui.label(n);
    }
    ui.separator();
    ui.label(format!("Events: {}", side.events.len()));
    for (e, cs) in &side.events {
        ui.group(|ui| {
            ui.strong(format!(
                "{} — {}",
                e.event_type,
                e.date
                    .as_ref()
                    .map(ToString::to_string)
                    .unwrap_or_else(|| "Undated".into())
            ));
            if let Some(id) = &e.place_id {
                ui.label(
                    app.get_place(id)
                        .map(|p| p.name)
                        .unwrap_or_else(|err| err.to_string()),
                );
            }
            if let Some(n) = &e.notes {
                ui.label(n);
            }
            for c in cs {
                ui.label(format!(
                    "Citation: {} | {} | {}",
                    app.get_source(&c.source_id)
                        .map(|s| s.title)
                        .unwrap_or_else(|err| err.to_string()),
                    c.page.as_deref().unwrap_or("No page"),
                    c.confidence
                ));
                if let Some(n) = &c.notes {
                    ui.label(n);
                }
            }
        });
    }
    ui.separator();
    ui.label(format!("Relationships: {}", side.relationships.len()));
    for r in &side.relationships {
        let other = if r.person1_id == side.person.id {
            &r.person2_id
        } else {
            &r.person1_id
        };
        ui.label(format!(
            "{}: {}",
            relationship_label(r, &side.person.id),
            app.get_person(other)
                .map(|p| p.display_name())
                .unwrap_or_else(|err| err.to_string())
        ));
        if let Some(n) = &r.notes {
            ui.label(n);
        }
    }
    ui.separator();
    ui.label(format!("Independent claims: {}", side.claims.len()));
    for claim in &side.claims {
        ui.label(format!(
            "{}: {} ({:?})",
            claim.field, claim.proposed_value, claim.status
        ));
    }
    ui.label(format!("Research tasks: {}", side.tasks.len()));
    for t in &side.tasks {
        ui.label(&t.description);
    }
    ui.label(format!("Media records: {}", side.media.len()));
    for (m, links) in &side.media {
        ui.label(format!("{} ({} link(s))", m.title, links.len()));
    }
}

impl KinforgeApp {
    pub(super) fn merge_window(&mut self, ctx: &egui::Context) {
        let Some(mut d) = self.merge_dialog.take() else {
            return;
        };
        let Some(app) = &self.app else {
            return;
        };
        let (mut open, mut cancel, mut execute, mut review, mut reset, mut swap) =
            (true, false, false, false, false, false);
        egui::Window::new("Review duplicate-person merge").open(&mut open).default_width(850.0).resizable(true).show(ctx,|ui|{
            ui.label("Only merge records you have determined represent the same person. Name similarity is not proof.");
            if let Some(r)=&d.review{
                ui.columns(2,|cols|{
                    cols[0].strong("KEEP — target identity");
                    egui::ScrollArea::vertical().id_salt("keep_side").max_height(340.0).show(&mut cols[0],|ui|side(ui,app,&r.target));
                    cols[1].strong("MERGE FROM — source identity removed");
                    egui::ScrollArea::vertical().id_salt("source_side").max_height(340.0).show(&mut cols[1],|ui|side(ui,app,&r.source));
                });
                ui.separator();
                ui.label(format!("Result: {} · {} names · {}",r.merged.display_name(),r.merged.names.len(),r.merged.sex));
                ui.label("All events, citations, relationship records, tasks, claims and media links are retained. The source person identity is removed.");
                for warning in &r.warnings{ui.colored_label(egui::Color32::YELLOW,warning);}
                for blocker in &r.blockers{ui.colored_label(egui::Color32::RED,blocker);}
                ui.checkbox(&mut d.confirmed,"I reviewed both records and confirmed they represent the same person.");
                execute=tracked_action(ui,"Confirm merge").clicked()&&d.confirmed&&r.blockers.is_empty();
                reset=tracked_action(ui,"Review again").clicked();
                swap=tracked_action(ui,"Reverse keep/remove").clicked();
            }else{
                ui.label(format!("Keep: {}",app.get_person(&d.target).map(|p|format!("{} [{}]",p.display_name(),p.id)).unwrap_or_else(|e|e.to_string())));
                ui.checkbox(&mut d.only_suggested,"Show matching full-name suggestions only");
                ui.text_edit_singleline(&mut d.search);
                let people=if d.only_suggested{app.duplicate_person_candidates(&d.target)}else{app.list_people()};
                match people{
                    Ok(people)=>{egui::ScrollArea::vertical().max_height(300.0).show(ui,|ui|{
                        for p in people{if p.id==d.target{continue;}let label=format!("{} · {} [{}]",p.display_name(),p.sex,p.id);
                            if !label.to_lowercase().contains(&d.search.to_lowercase())&&!p.names.iter().any(|n|n.full_name().to_lowercase().contains(&d.search.to_lowercase())){continue;}
                            ui.selectable_value(&mut d.source,Some(p.id),label);
                        }
                    });}
                    Err(e)=>{ui.colored_label(egui::Color32::RED,e.to_string());}
                }
                review=tracked_action(ui,"Review selected merge").clicked();
            }
            if let Some(error)=&d.error{ui.colored_label(egui::Color32::RED,error);}
            cancel=tracked_action(ui,"Cancel merge").clicked();
        });
        if cancel || !open {
            return;
        }
        if reset || swap {
            if swap {
                if let Some(source) = d.source.take() {
                    d.source = Some(std::mem::replace(&mut d.target, source));
                }
            }
            d.review = None;
            d.confirmed = false;
            d.error = None;
            review = true;
        }
        if review {
            d.confirmed = false;
            match d
                .source
                .as_ref()
                .ok_or_else(|| "Select the duplicate record first.".to_string())
                .and_then(|id| {
                    app.review_person_merge(id, &d.target)
                        .map_err(|e| e.to_string())
                }) {
                Ok(r) => {
                    d.review = Some(r);
                    d.error = None;
                }
                Err(e) => {
                    d.review = None;
                    d.error = Some(e);
                }
            }
        }
        if execute {
            if let Some(r) = &d.review {
                match app.commit_person_merge(r) {
                    Ok(result) => {
                        self.status_msg = format!(
                            "Merge complete. Recovery: {}",
                            result
                                .recovery
                                .map(|p| p.display().to_string())
                                .unwrap_or_else(|| "in-memory test".into())
                        );
                        self.selected_person_id = Some(result.person.id);
                        self.confirm_delete_person = None;
                        self.edit_person = None;
                        self.edit_event = None;
                        self.edit_relationship = None;
                        self.delete_relationship = None;
                        self.show_add_event = false;
                        self.show_add_relationship = false;
                        self.event_owner = None;
                        self.relationship_owner = None;
                        self.claim_edit = None;
                        self.task_edit = None;
                        self.media_library = media_library::Library::default();
                        self.refresh_people();
                        self.refresh_selected_person();
                        return;
                    }
                    Err(e) => {
                        d.error = Some(e.to_string());
                        d.confirmed = false;
                    }
                }
            }
        }
        self.merge_dialog = Some(d);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn frame(ctx: &egui::Context, ui: &mut KinforgeApp, events: Vec<egui::Event>) {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1200.0, 900.0),
            )),
            events,
            ..Default::default()
        };
        let _ = ctx.run_ui(input, |ctx| ui.merge_window(ctx.ctx()));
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
    #[test]
    fn merge_dialog_review_cancel_reverse_stale_and_confirm() {
        let mut ui = KinforgeApp::new();
        let a = Application::open_in_memory().unwrap();
        let p = a
            .add_person(Some("Synthetic"), Some("Same"), Sex::Unknown, None)
            .unwrap();
        let q = a
            .add_person(Some("Synthetic"), Some("Same"), Sex::Unknown, None)
            .unwrap();
        ui.app = Some(a);
        ui.refresh_people();
        let ctx = egui::Context::default();
        ui.merge_dialog = Some(Dialog::new(p.id.clone()));
        click(&ctx, &mut ui, "Review selected merge");
        assert!(ui.merge_dialog.as_ref().unwrap().error.is_some());
        ui.merge_dialog.as_mut().unwrap().source = Some(q.id.clone());
        click(&ctx, &mut ui, "Review selected merge");
        assert!(ui.merge_dialog.as_ref().unwrap().review.is_some());
        click(&ctx, &mut ui, "Confirm merge");
        assert_eq!(ui.app.as_ref().unwrap().list_people().unwrap().len(), 2);
        click(&ctx, &mut ui, "Cancel merge");
        assert!(ui.merge_dialog.is_none());
        let mut d = Dialog::new(p.id.clone());
        d.source = Some(q.id.clone());
        ui.merge_dialog = Some(d);
        click(&ctx, &mut ui, "Review selected merge");
        click(&ctx, &mut ui, "Reverse keep/remove");
        assert_eq!(ui.merge_dialog.as_ref().unwrap().target, q.id);
        ui.app
            .as_ref()
            .unwrap()
            .add_event(p.id.clone(), EventType::Birth, None, None, None)
            .unwrap();
        ui.merge_dialog.as_mut().unwrap().confirmed = true;
        click(&ctx, &mut ui, "Confirm merge");
        assert!(ui.merge_dialog.as_ref().unwrap().error.is_some());
        assert_eq!(ui.app.as_ref().unwrap().list_people().unwrap().len(), 2);
        click(&ctx, &mut ui, "Review again");
        ui.merge_dialog.as_mut().unwrap().confirmed = true;
        click(&ctx, &mut ui, "Confirm merge");
        assert!(ui.merge_dialog.is_none(), "{}", ui.status_msg);
        assert_eq!(ui.selected_person_id, Some(q.id.clone()));
        assert_eq!(
            ui.app
                .as_ref()
                .unwrap()
                .list_events_for_person(&q.id)
                .unwrap()
                .len(),
            1
        );
        assert!(ui.app.as_ref().unwrap().get_person(&p.id).is_err());
    }
}
