use anyhow::Result;
use clap::Subcommand;
use colored::Colorize;
use kinforge_app::Application;
use kinforge_core::{
    models::{EventDate, EventType, RelationshipType},
    KinforgeResult,
};
use kinforge_import_export::{export_gedcom_file_report, export_json_file};
use kinforge_reports::html_export;
use std::io::{BufWriter, Write};

#[derive(Subcommand)]
pub enum ExportCommands {
    /// Export to GEDCOM 5.5 format
    Gedcom {
        /// Output file path
        output: String,
    },
    /// Export to Kinforge JSON format
    Json {
        /// Output file path
        output: String,
    },
    /// Save a complete verified native SQLite library, including all managed originals
    Native {
        /// New output .db file (never overwrite)
        output: String,
    },
    /// Export people list to CSV (id, given, surname, sex, birth_year, death_year)
    Csv {
        /// Output file path
        output: String,
    },
    /// Export all events to CSV (person_id, person_name, event_type, date, place)
    EventsCsv {
        /// Output file path
        output: String,
    },
    /// Export all sources to CSV (id, title, author, year, citation_count)
    SourcesCsv {
        /// Output file path
        output: String,
    },
    /// Export all people as a self-contained single-file HTML document
    Html {
        /// Output file path (e.g. family.html)
        output: String,
    },
    /// Export places with coordinates as GeoJSON
    Geojson {
        /// Output file path (e.g. places.geojson)
        output: String,
    },
    /// Export all people as a Markdown family register document
    Markdown {
        /// Output file path (e.g. family.md)
        output: String,
    },
}

/// Preserve field contents verbatim; quote any RFC 4180 delimiter or newline.
fn csv_field(s: &str) -> String {
    if s.contains([',', '"', '\r', '\n']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_owned()
    }
}

/// The destination becomes visible only after the complete, consistent export
/// has been written and flushed. A failed query or write never publishes it.
fn publish_text_export(
    app: &Application,
    output: &str,
    write: impl FnOnce(&mut BufWriter<&mut std::fs::File>) -> KinforgeResult<()>,
) -> KinforgeResult<()> {
    kinforge_storage::backup::publish_new_file(std::path::Path::new(output), |file| {
        app.database().atomic(|| {
            let mut writer = BufWriter::new(file);
            write(&mut writer)?;
            writer.flush()?;
            Ok(())
        })
    })
}

pub fn handle(cmd: ExportCommands, app: &Application) -> Result<()> {
    match cmd {
        ExportCommands::Gedcom { output } => {
            let coverage =
                export_gedcom_file_report(app.database(), std::path::Path::new(&output))?;
            eprintln!("{coverage}");
            println!(
                "{} {}",
                "Exported GEDCOM \u{2192}".green().bold(),
                output.bold()
            );
        }
        ExportCommands::Json { output } => {
            export_json_file(app.database(), std::path::Path::new(&output))?;
            println!(
                "{} {}",
                "Exported JSON \u{2192}".green().bold(),
                output.bold()
            );
        }
        ExportCommands::Native { output } => {
            app.backup_to(std::path::Path::new(&output))?;
            println!("Verified native library: {output}");
        }
        ExportCommands::Csv { output } => {
            let mut people_count = 0usize;
            publish_text_export(app, &output, |writer| {
                let people = app.list_people()?;
                people_count = people.len();

                write!(writer, "id,given,surname,sex,birth_year,death_year\r\n")?;

                for p in &people {
                    let given = p
                        .names
                        .first()
                        .and_then(|n| n.given.as_deref())
                        .unwrap_or("");
                    let surname = p
                        .names
                        .first()
                        .and_then(|n| n.surname.as_deref())
                        .unwrap_or("");
                    let events = app.list_events_for_person(&p.id)?;

                    let birth_year = events
                        .iter()
                        .find(|e| matches!(e.event_type, EventType::Birth))
                        .and_then(|e| e.date.as_ref())
                        .and_then(|d| match d {
                            EventDate::Exact(nd) | EventDate::Approximate(nd) => {
                                Some(nd.year_string())
                            }
                            _ => None,
                        })
                        .unwrap_or_default();

                    let death_year = events
                        .iter()
                        .find(|e| matches!(e.event_type, EventType::Death))
                        .and_then(|e| e.date.as_ref())
                        .and_then(|d| match d {
                            EventDate::Exact(nd) | EventDate::Approximate(nd) => {
                                Some(nd.year_string())
                            }
                            _ => None,
                        })
                        .unwrap_or_default();

                    write!(
                        writer,
                        "{},{},{},{},{},{}\r\n",
                        p.id,
                        csv_field(given),
                        csv_field(surname),
                        p.sex,
                        birth_year,
                        death_year
                    )?;
                }

                Ok(())
            })?;
            println!(
                "{} {} {}",
                "Exported CSV \u{2192}".green().bold(),
                output.bold(),
                format!("({} people)", people_count).bright_black()
            );
        }

        ExportCommands::EventsCsv { output } => {
            let mut row_count = 0usize;
            publish_text_export(app, &output, |writer| {
                let people = app.list_people()?;

                write!(writer, "person_id,person_name,event_type,date,place\r\n")?;

                let id_str = |id: &kinforge_core::models::PersonId| id.as_str();

                for p in &people {
                    let name = p.display_name();
                    let events = app.list_events_for_person(&p.id)?;
                    for ev in &events {
                        let date_str = ev.date.as_ref().map(|d| d.to_string()).unwrap_or_default();
                        let place_str = ev
                            .place_id
                            .as_ref()
                            .map(|pid| app.get_place(pid))
                            .transpose()?
                            .map(|pl| pl.name)
                            .unwrap_or_default();
                        write!(
                            writer,
                            "{},{},{},{},{}\r\n",
                            csv_field(&id_str(&p.id)),
                            csv_field(&name),
                            csv_field(&ev.event_type.to_string()),
                            csv_field(&date_str),
                            csv_field(&place_str)
                        )?;
                        row_count += 1;
                    }
                }
                Ok(())
            })?;
            println!(
                "{} {} {}",
                "Exported events CSV \u{2192}".green().bold(),
                output.bold(),
                format!("({} events)", row_count).bright_black()
            );
        }

        ExportCommands::SourcesCsv { output } => {
            let mut source_count = 0usize;
            publish_text_export(app, &output, |writer| {
                let sources = app.list_sources()?;
                source_count = sources.len();

                write!(writer, "id,title,author,year,citation_count\r\n")?;
                for s in &sources {
                    let citation_count = app.list_citations_for_source(&s.id)?.len();
                    write!(
                        writer,
                        "{},{},{},{},{}\r\n",
                        csv_field(&s.id.as_str()),
                        csv_field(&s.title),
                        csv_field(s.author.as_deref().unwrap_or("")),
                        s.year.map(|y| y.to_string()).unwrap_or_default(),
                        citation_count
                    )?;
                }
                Ok(())
            })?;
            println!(
                "{} {} {}",
                "Exported sources CSV \u{2192}".green().bold(),
                output.bold(),
                format!("({} sources)", source_count).bright_black()
            );
        }

        ExportCommands::Html { output } => {
            let (html, people_count) = app
                .database()
                .atomic(|| Ok((html_export(app.database())?, app.list_people()?.len())))?;
            kinforge_storage::backup::publish_new_file(std::path::Path::new(&output), |f| {
                f.write_all(html.as_bytes())?;
                Ok(())
            })?;
            println!(
                "{} {} {}",
                "Exported HTML \u{2192}".green().bold(),
                output.bold(),
                format!("({} people, {} bytes)", people_count, html.len()).bright_black()
            );
        }

        ExportCommands::Markdown { output } => {
            let mut people_count = 0usize;
            publish_text_export(app, &output, |w| {
                let mut people = app.list_people()?;
                people.sort_by_key(|a| a.display_name());
                people_count = people.len();

                writeln!(w, "# Family History Register")?;
                writeln!(w)?;
                writeln!(w, "_Generated by Kinforge_")?;
                writeln!(w)?;
                writeln!(w, "---")?;
                writeln!(w)?;

                for p in &people {
                    let events = app.list_events_for_person(&p.id)?;

                    let birth_year = events
                        .iter()
                        .find(|e| matches!(e.event_type, EventType::Birth))
                        .and_then(|e| e.date.as_ref())
                        .and_then(|d| match d {
                            EventDate::Exact(nd) | EventDate::Approximate(nd) => {
                                Some(nd.year_string())
                            }
                            _ => None,
                        });
                    let death_year = events
                        .iter()
                        .find(|e| matches!(e.event_type, EventType::Death))
                        .and_then(|e| e.date.as_ref())
                        .and_then(|d| match d {
                            EventDate::Exact(nd) | EventDate::Approximate(nd) => {
                                Some(nd.year_string())
                            }
                            _ => None,
                        });

                    let life_str = match (birth_year.as_deref(), death_year.as_deref()) {
                        (Some(b), Some(d)) => format!(" (b. {} – d. {})", b, d),
                        (Some(b), None) => format!(" (b. {})", b),
                        (None, Some(d)) => format!(" (d. {})", d),
                        (None, None) => String::new(),
                    };

                    writeln!(w, "## {}{}", p.display_name(), life_str)?;
                    writeln!(w)?;
                    writeln!(w, "**ID:** `{}`  ", p.id)?;
                    writeln!(w, "**Sex:** {}  ", p.sex)?;
                    if let Some(ref notes) = p.notes {
                        writeln!(w)?;
                        writeln!(w, "_{}_", notes.replace('_', "\\_"))?;
                    }

                    if !events.is_empty() {
                        writeln!(w)?;
                        writeln!(w, "### Events")?;
                        writeln!(w)?;
                        for ev in &events {
                            let date_s =
                                ev.date.as_ref().map(|d| d.to_string()).unwrap_or_default();
                            let place_s = ev
                                .place_id
                                .as_ref()
                                .map(|pid| app.get_place(pid))
                                .transpose()?
                                .map(|pl| format!(", {}", pl.name))
                                .unwrap_or_default();
                            writeln!(
                                w,
                                "- **{}**{}{}",
                                ev.event_type,
                                if date_s.is_empty() {
                                    String::new()
                                } else {
                                    format!(": {}", date_s)
                                },
                                place_s
                            )?;
                        }
                    }

                    let rels = app.list_relationships_for_person(&p.id)?;
                    if !rels.is_empty() {
                        writeln!(w)?;
                        writeln!(w, "### Relationships")?;
                        writeln!(w)?;
                        for rel in &rels {
                            let is_p1 = rel.person1_id == p.id;
                            let other_id = if is_p1 {
                                &rel.person2_id
                            } else {
                                &rel.person1_id
                            };
                            let other_name = app.get_person(other_id)?.display_name();
                            let label = match (&rel.rel_type, is_p1) {
                                (RelationshipType::ParentChild, true) => "Parent of",
                                (RelationshipType::ParentChild, false) => "Child of",
                                (RelationshipType::Spouse, _) => "Spouse of",
                                (RelationshipType::Sibling, _) => "Sibling of",
                                (RelationshipType::AdoptiveParent, true) => "Adoptive parent of",
                                (RelationshipType::AdoptiveParent, false) => "Adopted by",
                                (RelationshipType::Godparent, true) => "Godparent of",
                                (RelationshipType::Godparent, false) => "Godchild of",
                                (RelationshipType::HalfSibling, _) => "Half-sibling of",
                                (RelationshipType::StepParent, true) => "Stepparent of",
                                (RelationshipType::StepParent, false) => "Stepchild of",
                                (RelationshipType::Foster, true) => "Foster parent of",
                                (RelationshipType::Foster, false) => "Foster child of",
                            };
                            writeln!(w, "- **{}** {}", label, other_name)?;
                        }
                    }

                    writeln!(w)?;
                    writeln!(w, "---")?;
                    writeln!(w)?;
                }

                Ok(())
            })?;
            println!(
                "{} {} {}",
                "Exported Markdown →".green().bold(),
                output.bold(),
                format!("({} people)", people_count).bright_black()
            );
        }

        ExportCommands::Geojson { output } => {
            let places = app.list_places()?;
            let mut features = Vec::new();
            let mut omitted = 0usize;
            for p in &places {
                let (Some(lat), Some(lon)) = (p.latitude, p.longitude) else {
                    omitted += 1;
                    continue;
                };
                if !lat.is_finite()
                    || !lon.is_finite()
                    || !(-90.0..=90.0).contains(&lat)
                    || !(-180.0..=180.0).contains(&lon)
                {
                    return Err(kinforge_core::KinforgeError::Validation(format!(
                        "Invalid coordinates for place {}",
                        p.id
                    ))
                    .into());
                }
                features.push(serde_json::json!({
                    "type": "Feature",
                    "geometry": {"type": "Point", "coordinates": [lon, lat]},
                    "properties": {"id": p.id.as_str(), "name": p.name}
                }));
            }
            let count = features.len();
            let geojson = serde_json::json!({"type": "FeatureCollection", "features": features});
            kinforge_storage::backup::publish_new_file(std::path::Path::new(&output), |f| {
                serde_json::to_writer_pretty(&mut *f, &geojson)
                    .map_err(|e| kinforge_core::KinforgeError::ImportExport(e.to_string()))?;
                f.write_all(b"\n")?;
                Ok(())
            })?;
            println!("Exported GeoJSON to {output} ({count} places with coordinates)");
            eprintln!("{omitted} places omitted because their coordinate pair is incomplete; historical coordinate assertions are not included.");
        }
    }
    Ok(())
}
