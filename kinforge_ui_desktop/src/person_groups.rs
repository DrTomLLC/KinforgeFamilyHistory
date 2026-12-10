//! Library-scoped personal collections, independent of family relationships.
use eframe::egui;
use kinforge_app::Application;
use kinforge_core::models::{PersonGroup, PersonGroupId, PersonId};
use std::collections::HashSet;

#[derive(Default)]
pub(crate) struct Workspace {
    groups: Vec<PersonGroup>,
    active: Option<PersonGroupId>,
    members: HashSet<PersonId>,
    pub(crate) new_name: String,
    rename: String,
    manage_open: bool,
    error: Option<String>,
}
impl Workspace {
    pub(crate) fn refresh(&mut self, app: &Application) {
        match app.list_person_groups() {
            Ok(groups) => {
                self.groups = groups;
                self.error = None;
                self.rebuild();
            }
            Err(e) => self.error = Some(format!("Cannot read groups: {e}")),
        }
    }
    fn rebuild(&mut self) {
        self.members.clear();
        if let Some(group) = self
            .groups
            .iter()
            .find(|g| Some(&g.id) == self.active.as_ref())
        {
            self.members.extend(group.members.iter().cloned());
        } else {
            self.active = None;
        }
    }
    #[cfg(feature = "native-qa")]
    pub(crate) fn select_for_qa(&mut self, id: PersonGroupId) {
        self.active = Some(id);
        self.manage_open = true;
        self.rebuild();
    }
    pub(crate) fn clear_filter(&mut self) {
        self.active = None;
        self.members.clear();
    }
    pub(crate) fn members(&self) -> Option<&HashSet<PersonId>> {
        self.active.as_ref().map(|_| &self.members)
    }
    pub(crate) fn controls(
        &mut self,
        ui: &mut egui::Ui,
        app: &Application,
        selected: Option<&PersonId>,
        editing: bool,
    ) {
        let mut choose = self.active.clone();
        let label = self
            .groups
            .iter()
            .find(|g| Some(&g.id) == choose.as_ref())
            .map(|g| format!("{} ({})", g.name, g.members.len()))
            .unwrap_or_else(|| "All people".into());
        egui::ComboBox::from_id_salt("people_group_filter")
            .selected_text(label)
            .width(120.)
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut choose, None, "All people");
                for group in &self.groups {
                    ui.selectable_value(
                        &mut choose,
                        Some(group.id.clone()),
                        format!("{} ({})", group.name, group.members.len()),
                    );
                }
            });
        if choose != self.active {
            self.active = choose;
            self.rename.clear();
            self.rebuild();
        }
        if crate::tracked_control(ui.button("Manage groups…"), "groups:manage").clicked() {
            self.manage_open = !self.manage_open;
        }
        let mut open = self.manage_open;
        egui::Window::new("Manage person groups")
            .id(egui::Id::new("person-group-manager"))
            .open(&mut open)
            .default_width(340.0)
            .max_width(420.0)
            .max_height(360.0)
            .default_pos(egui::pos2(420.0, 120.0))
            .resizable(true)
            .scroll(true)
            .show(ui.ctx(), |ui| {
                ui.label("Collections of people, not family relationships.");
                ui.label(format!(
                    "Active collection: {}",
                    self.groups
                        .iter()
                        .find(|g| Some(&g.id) == self.active.as_ref())
                        .map_or("All people", |g| g.name.as_str())
                ));
                ui.separator();
                ui.text_edit_singleline(&mut self.new_name);
                if crate::tracked_control(
                    ui.add_enabled(
                        !editing && !self.new_name.trim().is_empty(),
                        egui::Button::new("Create group"),
                    ),
                    "groups:create",
                )
                .clicked()
                {
                    match app.create_person_group(&self.new_name) {
                        Ok(group) => {
                            self.new_name.clear();
                            self.active = Some(group.id);
                            self.refresh(app);
                        }
                        Err(e) => self.error = Some(e.to_string()),
                    }
                }
                if let Some(id) = self.active.clone() {
                    if let Some(person) = selected {
                        ui.small(format!("Selected record: {}", person.as_str()));
                        let member = self.members.contains(person);
                        let action = if member {
                            "Remove selected person"
                        } else {
                            "Add selected person"
                        };
                        if crate::tracked_control(
                            ui.add_enabled(!editing, egui::Button::new(action)),
                            "groups:membership",
                        )
                        .clicked()
                        {
                            match app.set_person_group_member(&id, person, !member) {
                                Ok(()) => self.refresh(app),
                                Err(e) => self.error = Some(e.to_string()),
                            }
                        }
                    }
                    ui.label("Rename selected group");
                    ui.text_edit_singleline(&mut self.rename);
                    if ui
                        .add_enabled(
                            !editing && !self.rename.trim().is_empty(),
                            egui::Button::new("Rename"),
                        )
                        .clicked()
                    {
                        match app.rename_person_group(&id, &self.rename) {
                            Ok(()) => {
                                self.rename.clear();
                                self.refresh(app);
                            }
                            Err(e) => self.error = Some(e.to_string()),
                        }
                    }
                    if ui
                        .add_enabled(
                            !editing && self.members.is_empty(),
                            egui::Button::new("Delete empty group"),
                        )
                        .clicked()
                    {
                        match app.delete_empty_person_group(&id) {
                            Ok(()) => self.refresh(app),
                            Err(e) => self.error = Some(e.to_string()),
                        }
                    }
                }
                if ui.button("Refresh groups").clicked() {
                    self.refresh(app);
                }
                if let Some(e) = &self.error {
                    ui.label(e);
                }
            });
        self.manage_open = open;
    }
}
