use anyhow::Result;
use clap::Subcommand;
use colored::Colorize;
use kinforge_app::Application;
use kinforge_core::models::{NameType, RelationshipType, Sex};
use kinforge_reports::individual_report;

#[derive(Subcommand)]
pub enum PersonCommands {
    /// Add a new person
    Add {
        #[arg(long)]
        given: Option<String>,
        #[arg(long)]
        surname: Option<String>,
        #[arg(long, default_value = "unknown")]
        sex: String,
        #[arg(long)]
        notes: Option<String>,
    },
    /// List all people
    List {
        /// Sort order: name (default) or birth-year
        #[arg(long, default_value = "name")]
        sort: String,
    },
    /// Show full details for a person
    Show { id: String },
    /// Update a person's sex or notes (use 'person add-name' to add names)
    Update {
        id: String,
        #[arg(long)]
        sex: Option<String>,
        #[arg(long)]
        notes: Option<String>,
        /// Remove the notes field entirely
        #[arg(long)]
        clear_notes: bool,
    },
    /// Add an alternative name to a person
    AddName {
        id: String,
        #[arg(long)]
        given: Option<String>,
        #[arg(long)]
        surname: Option<String>,
        #[arg(long, default_value = "birth")]
        name_type: String,
    },
    /// Edit an existing name entry in-place (by 0-based index shown in 'person show')
    UpdateName {
        id: String,
        #[arg(long, default_value = "0")]
        index: usize,
        #[arg(long)]
        given: Option<String>,
        #[arg(long)]
        surname: Option<String>,
        #[arg(long)]
        name_type: Option<String>,
    },
    /// Delete a name entry by index (cannot delete the only name)
    DeleteName {
        id: String,
        #[arg(long, default_value = "0")]
        index: usize,
    },
    /// List this person's parents
    Parents { id: String },
    /// List this person's children
    Children { id: String },
    /// Record that someone is a parent of this person
    AddParent {
        /// The child's ID (full UUID or short prefix)
        id: String,
        /// The parent's ID (full UUID or short prefix)
        #[arg(long)]
        parent: String,
        #[arg(long)]
        notes: Option<String>,
    },
    /// Record that someone is a child of this person
    AddChild {
        /// The parent's ID (full UUID or short prefix)
        id: String,
        /// The child's ID (full UUID or short prefix)
        #[arg(long)]
        child: String,
        #[arg(long)]
        notes: Option<String>,
    },
    /// Record a spouse relationship with another person
    AddSpouse {
        id: String,
        #[arg(long)]
        spouse: String,
        #[arg(long)]
        notes: Option<String>,
    },
    /// Record an adoptive-parent relationship
    AddAdoptiveParent {
        id: String,
        #[arg(long)]
        parent: String,
        #[arg(long)]
        notes: Option<String>,
    },
    /// Record a godparent relationship
    AddGodparent {
        id: String,
        #[arg(long)]
        godparent: String,
        #[arg(long)]
        notes: Option<String>,
    },
    /// Merge another person (--from) into this one, then delete the duplicate
    Merge {
        /// Target person: the one to keep (ID or short prefix)
        id: String,
        /// Source person: the duplicate to merge in and delete (ID or short prefix)
        #[arg(long)]
        from: String,
    },
    /// Find the shortest relationship path between two people
    Path {
        /// Starting person (ID or prefix)
        #[arg(long)]
        from: String,
        /// Ending person (ID or prefix)
        #[arg(long)]
        to: String,
    },
    /// Delete a person (also deletes their events and relationships)
    Delete { id: String },
}

pub fn handle(cmd: PersonCommands, app: &Application) -> Result<()> {
    match cmd {
        PersonCommands::Add {
            given,
            surname,
            sex,
            notes,
        } => {
            let sex_val: Sex = sex.parse()?;
            let person = app.add_person(
                given.as_deref(),
                surname.as_deref(),
                sex_val,
                notes.as_deref(),
            )?;
            println!(
                "{} {} {}",
                "Added:".green().bold(),
                person.display_name().bold(),
                format!("({})", person.id).bright_black()
            );
        }

        PersonCommands::List { sort } => {
            let mut people = app.list_people()?;
            match sort.as_str() {
                "birth-year" | "birth_year" | "birthyear" => {
                    // Sort by birth year using events (best-effort; None sorts last)
                    let mut with_years: Vec<_> = people
                        .into_iter()
                        .map(|p| {
                            let year = app
                                .list_events_for_person(&p.id)
                                .unwrap_or_default()
                                .into_iter()
                                .find(|e| {
                                    matches!(e.event_type, kinforge_core::models::EventType::Birth)
                                })
                                .and_then(|e| e.date)
                                .and_then(|d| match d {
                                    kinforge_core::models::EventDate::Exact(nd)
                                    | kinforge_core::models::EventDate::Approximate(nd) => {
                                        nd.format("%Y").to_string().parse::<i32>().ok()
                                    }
                                    _ => None,
                                });
                            (p, year)
                        })
                        .collect();
                    with_years.sort_by_key(|a| a.1);
                    people = with_years.into_iter().map(|(p, _)| p).collect();
                }
                _ => {
                    // Default: sort by display name
                    people.sort_by_key(|a| a.display_name());
                }
            }
            if people.is_empty() {
                println!("{}", "No people in database.".bright_black());
            } else {
                println!(
                    "{}\n",
                    format!("  {} people  ", people.len())
                        .bold()
                        .bright_cyan()
                        .on_black()
                );
                for p in &people {
                    let events = app.list_events_for_person(&p.id).unwrap_or_default();
                    let birth_year = events
                        .iter()
                        .find(|e| matches!(e.event_type, kinforge_core::models::EventType::Birth))
                        .and_then(|e| e.date.as_ref())
                        .and_then(|d| match d {
                            kinforge_core::models::EventDate::Exact(nd)
                            | kinforge_core::models::EventDate::Approximate(nd) => {
                                Some(nd.format("%Y").to_string())
                            }
                            _ => None,
                        });
                    let death_year = events
                        .iter()
                        .find(|e| matches!(e.event_type, kinforge_core::models::EventType::Death))
                        .and_then(|e| e.date.as_ref())
                        .and_then(|d| match d {
                            kinforge_core::models::EventDate::Exact(nd)
                            | kinforge_core::models::EventDate::Approximate(nd) => {
                                Some(nd.format("%Y").to_string())
                            }
                            _ => None,
                        });
                    let life_str = match (birth_year, death_year) {
                        (Some(b), Some(d)) => {
                            format!(" {}", format!("b.{} \u{2013} d.{}", b, d).yellow())
                        }
                        (Some(b), None) => format!(" {}", format!("b.{}", b).yellow()),
                        (None, Some(d)) => format!(" {}", format!("d.{}", d).yellow()),
                        (None, None) => String::new(),
                    };
                    println!(
                        "  {} {} {}{}",
                        p.id.to_string().bright_black(),
                        p.display_name().bold(),
                        format!("({})", p.sex).bright_black(),
                        life_str
                    );
                }
            }
        }

        PersonCommands::Show { id } => {
            let pid = app.resolve_person_id(&id)?;
            let report = individual_report(app.database(), &pid)?;
            print!("{}", report);
        }

        PersonCommands::Update {
            id,
            sex,
            notes,
            clear_notes,
        } => {
            let pid = app.resolve_person_id(&id)?;
            let mut person = app.get_person(&pid)?;
            if let Some(s) = sex {
                person.sex = s.parse()?;
            }
            if clear_notes {
                person.notes = None;
            } else if let Some(n) = notes {
                person.notes = Some(n);
            }
            app.update_person(person)?;
            println!("{} {}", "Updated:".green().bold(), id.bright_black());
        }

        PersonCommands::AddName {
            id,
            given,
            surname,
            name_type,
        } => {
            let pid = app.resolve_person_id(&id)?;
            let nt: NameType = name_type.parse()?;
            let person = app.add_name_to_person(&pid, given.as_deref(), surname.as_deref(), nt)?;
            println!(
                "{} {} {} {}",
                "Added name to".green().bold(),
                person.display_name().bold(),
                "\u{2014}".bright_black(),
                format!("{} name(s) total", person.names.len()).bright_black()
            );
        }

        PersonCommands::UpdateName {
            id,
            index,
            given,
            surname,
            name_type,
        } => {
            let pid = app.resolve_person_id(&id)?;
            let given_opt = given.map(|g| if g.is_empty() { None } else { Some(g) });
            let surname_opt = surname.map(|s| if s.is_empty() { None } else { Some(s) });
            let nt_opt = name_type
                .as_deref()
                .map(|s| s.parse::<NameType>())
                .transpose()?;
            let person = app.update_name_on_person(&pid, index, given_opt, surname_opt, nt_opt)?;
            println!(
                "{} name [{}] on {} {}",
                "Updated:".green().bold(),
                index.to_string().yellow(),
                person.display_name().bold(),
                format!("({})", person.id).bright_black()
            );
        }

        PersonCommands::DeleteName { id, index } => {
            let pid = app.resolve_person_id(&id)?;
            let person = app.delete_name_from_person(&pid, index)?;
            println!(
                "{} name [{}] from {} {}",
                "Deleted:".yellow().bold(),
                index.to_string().yellow(),
                person.display_name().bold(),
                format!("— {} name(s) remain", person.names.len()).bright_black()
            );
        }

        PersonCommands::Parents { id } => {
            let pid = app.resolve_person_id(&id)?;
            let person = app.get_person(&pid)?;
            let rels = app.list_relationships_for_person(&pid)?;
            let parents: Vec<_> = rels
                .iter()
                .filter(|r| r.rel_type == RelationshipType::ParentChild && r.person2_id == pid)
                .collect();
            if parents.is_empty() {
                println!(
                    "{} {}",
                    "No parents recorded for".bright_black(),
                    person.display_name().bold()
                );
            } else {
                println!(
                    "{}\n",
                    format!("  Parents of {}  ", person.display_name())
                        .bold()
                        .bright_cyan()
                        .on_black()
                );
                for r in &parents {
                    if let Ok(parent) = app.get_person(&r.person1_id) {
                        println!(
                            "  {} {} {}",
                            r.person1_id.to_string().bright_black(),
                            parent.display_name().bold(),
                            format!("({})", parent.sex).bright_black()
                        );
                    }
                }
            }
        }

        PersonCommands::Children { id } => {
            let pid = app.resolve_person_id(&id)?;
            let person = app.get_person(&pid)?;
            let rels = app.list_relationships_for_person(&pid)?;
            let children: Vec<_> = rels
                .iter()
                .filter(|r| r.rel_type == RelationshipType::ParentChild && r.person1_id == pid)
                .collect();
            if children.is_empty() {
                println!(
                    "{} {}",
                    "No children recorded for".bright_black(),
                    person.display_name().bold()
                );
            } else {
                println!(
                    "{}\n",
                    format!("  Children of {}  ", person.display_name())
                        .bold()
                        .bright_cyan()
                        .on_black()
                );
                for r in &children {
                    if let Ok(child) = app.get_person(&r.person2_id) {
                        println!(
                            "  {} {} {}",
                            r.person2_id.to_string().bright_black(),
                            child.display_name().bold(),
                            format!("({})", child.sex).bright_black()
                        );
                    }
                }
            }
        }

        PersonCommands::AddParent { id, parent, notes } => {
            let child_id = app.resolve_person_id(&id)?;
            let parent_id = app.resolve_person_id(&parent)?;
            let child = app.get_person(&child_id)?;
            let par = app.get_person(&parent_id)?;
            app.add_parent(child_id, parent_id, notes.as_deref())?;
            println!(
                "{} {} {} {}",
                "Linked:".green().bold(),
                par.display_name().bold(),
                "\u{2192} parent of \u{2192}".bright_black(),
                child.display_name().bold()
            );
        }

        PersonCommands::AddChild { id, child, notes } => {
            let parent_id = app.resolve_person_id(&id)?;
            let child_id = app.resolve_person_id(&child)?;
            let parent = app.get_person(&parent_id)?;
            let ch = app.get_person(&child_id)?;
            app.add_child(parent_id, child_id, notes.as_deref())?;
            println!(
                "{} {} {} {}",
                "Linked:".green().bold(),
                parent.display_name().bold(),
                "\u{2192} parent of \u{2192}".bright_black(),
                ch.display_name().bold()
            );
        }

        PersonCommands::AddSpouse { id, spouse, notes } => {
            let p1 = app.resolve_person_id(&id)?;
            let p2 = app.resolve_person_id(&spouse)?;
            let n1 = app.get_person(&p1)?.display_name();
            let n2 = app.get_person(&p2)?.display_name();
            app.add_spouse(p1, p2, notes.as_deref())?;
            println!(
                "{} {} {} {}",
                "Linked:".green().bold(),
                n1.bold(),
                "\u{2194} spouse \u{2194}".bright_black(),
                n2.bold()
            );
        }

        PersonCommands::AddAdoptiveParent { id, parent, notes } => {
            let child_id = app.resolve_person_id(&id)?;
            let parent_id = app.resolve_person_id(&parent)?;
            let child_name = app.get_person(&child_id)?.display_name();
            let parent_name = app.get_person(&parent_id)?.display_name();
            app.add_relationship(
                kinforge_core::models::RelationshipType::AdoptiveParent,
                parent_id,
                child_id,
                notes.as_deref(),
            )?;
            println!(
                "{} {} {} {}",
                "Linked:".green().bold(),
                parent_name.bold(),
                "\u{2192} adoptive parent of \u{2192}".bright_black(),
                child_name.bold()
            );
        }

        PersonCommands::AddGodparent {
            id,
            godparent,
            notes,
        } => {
            let child_id = app.resolve_person_id(&id)?;
            let gp_id = app.resolve_person_id(&godparent)?;
            let child_name = app.get_person(&child_id)?.display_name();
            let gp_name = app.get_person(&gp_id)?.display_name();
            app.add_relationship(
                kinforge_core::models::RelationshipType::Godparent,
                gp_id,
                child_id,
                notes.as_deref(),
            )?;
            println!(
                "{} {} {} {}",
                "Linked:".green().bold(),
                gp_name.bold(),
                "\u{2192} godparent of \u{2192}".bright_black(),
                child_name.bold()
            );
        }

        PersonCommands::Merge { id, from } => {
            let target_id = app.resolve_person_id(&id)?;
            let source_id = app.resolve_person_id(&from)?;
            let source_name = app.get_person(&source_id)?.display_name();
            let merged = app.merge_person(&source_id, &target_id)?;
            println!(
                "{} {} {} {} {} {}",
                "Merged:".green().bold(),
                source_name.bold(),
                "\u{2192}".bright_black(),
                merged.display_name().bold(),
                "\u{2014}".bright_black(),
                format!("{} name(s), kept target ID", merged.names.len()).bright_black()
            );
        }

        PersonCommands::Path { from, to } => {
            let from_id = app.resolve_person_id(&from)?;
            let to_id = app.resolve_person_id(&to)?;
            let from_name = app.get_person(&from_id)?.display_name();
            let to_name = app.get_person(&to_id)?.display_name();
            match app.find_relationship_path(&from_id, &to_id)? {
                None => {
                    println!(
                        "{} {} {} {}",
                        "No relationship path found between".bright_black(),
                        from_name.bold(),
                        "and".bright_black(),
                        to_name.bold()
                    );
                }
                Some(path) => {
                    let hops = path.steps.len().saturating_sub(1);
                    println!(
                        "{} {} {} {} {} \n",
                        "Path:".bold().bright_cyan(),
                        from_name.bold(),
                        "\u{2192}".bright_black(),
                        to_name.bold(),
                        format!("({} hop{})", hops, if hops == 1 { "" } else { "s" })
                            .bright_black()
                    );
                    for line in path.describe() {
                        println!("  {}", line);
                    }
                }
            }
        }

        PersonCommands::Delete { id } => {
            let pid = app.resolve_person_id(&id)?;
            app.delete_person(&pid)?;
            println!("{} {}", "Deleted:".yellow().bold(), id.bright_black());
        }
    }
    Ok(())
}
