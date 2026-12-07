use anyhow::{bail, Result};
use clap::Subcommand;
use colored::Colorize;
use kinforge_app::Application;
use kinforge_core::models::{EventDate, EventType};

#[derive(Subcommand)]
pub enum EventCommands {
    /// Add an event for a person
    Add {
        #[arg(long)]
        person: String,
        #[arg(long)]
        event_type: String,
        /// Date: YYYY, YYYY-MM, YYYY-MM-DD, or an original expression with --qualifier verbatim
        #[arg(long)]
        date: Option<String>,
        /// Date qualifier: exact (default), approximate, before, after, between, verbatim
        #[arg(long, default_value = "exact")]
        qualifier: String,
        /// Second date for 'between' qualifier (YYYY-MM-DD)
        #[arg(long)]
        date2: Option<String>,
        /// Optional place name (reuse only an unambiguous match)
        #[arg(long, conflicts_with = "place_id")]
        place: Option<String>,
        /// Existing place UUID or unique prefix
        #[arg(long)]
        place_id: Option<String>,
        #[arg(long)]
        notes: Option<String>,
    },
    /// List events for a person
    List { person: String },
    /// Show a single event
    Show { id: String },
    /// Update an event's type, date, place, or notes
    Update {
        id: String,
        /// Change the event type (birth, death, marriage, etc.)
        #[arg(long)]
        event_type: Option<String>,
        /// Date: YYYY, YYYY-MM, YYYY-MM-DD, or an original expression with --qualifier verbatim
        #[arg(long)]
        date: Option<String>,
        /// Date qualifier: exact (default), approximate, before, after, between, verbatim
        #[arg(long, default_value = "exact")]
        qualifier: String,
        /// Second date for 'between' qualifier (YYYY-MM-DD)
        #[arg(long)]
        date2: Option<String>,
        /// Remove the date entirely
        #[arg(long)]
        clear_date: bool,
        /// Place name — searched first; created if not found
        #[arg(long)]
        place: Option<String>,
        #[arg(long)]
        notes: Option<String>,
    },
    /// Delete an event
    Delete { id: String },
}

/// Parse dates without inventing missing calendar precision.
fn parse_event_date(date_str: &str, qualifier: &str, date2_str: Option<&str>) -> Result<EventDate> {
    let qualifier = qualifier.to_lowercase();
    if qualifier == "verbatim" {
        let value = date_str.trim();
        if value.is_empty() || value.contains(['\r', '\n']) {
            bail!("Verbatim date must be a non-empty single-line expression");
        }
        return Ok(EventDate::Verbatim(value.to_owned()));
    }
    let parse = |value: &str| {
        EventDate::parse_calendar_input(value).ok_or_else(|| {
            anyhow::anyhow!(
                "Invalid date '{}'. Use YYYY, YYYY-MM or YYYY-MM-DD, or --qualifier verbatim.",
                value
            )
        })
    };
    let format = |date: &EventDate| match date {
        EventDate::Exact(d) => d.short().to_uppercase(),
        other => other.to_string(),
    };
    let first = parse(date_str)?;
    if matches!(qualifier.as_str(), "between" | "bet") {
        let second =
            parse(date2_str.ok_or_else(|| anyhow::anyhow!("--date2 is required for between"))?)?;
        return match (&first, &second) {
            (EventDate::Exact(a), EventDate::Exact(b)) if a <= b => Ok(EventDate::Between(*a, *b)),
            (EventDate::Exact(_), EventDate::Exact(_)) => {
                bail!("Between start date must precede end date")
            }
            _ => Ok(EventDate::Verbatim(format!(
                "BET {} AND {}",
                format(&first),
                format(&second)
            ))),
        };
    }
    let (kind, prefix) = match qualifier.as_str() {
        "exact" | "e" => return Ok(first),
        "approximate" | "abt" | "about" | "approx" => ("approximate", "ABT"),
        "before" | "bef" | "b" => ("before", "BEF"),
        "after" | "aft" | "a" => ("after", "AFT"),
        other => bail!("Unknown date qualifier '{}'", other),
    };
    match first {
        EventDate::Exact(date) => EventDate::from_parts(kind, Some(&date.iso()), None)
            .ok_or_else(|| anyhow::anyhow!("Could not represent date")),
        EventDate::Verbatim(value) => Ok(EventDate::Verbatim(format!("{prefix} {value}"))),
        _ => unreachable!("Calendar input returns only exact or partial dates"),
    }
}

pub fn handle(cmd: EventCommands, app: &Application) -> Result<()> {
    match cmd {
        EventCommands::Add {
            person,
            event_type,
            date,
            qualifier,
            date2,
            place,
            place_id,
            notes,
        } => {
            let pid = app.resolve_person_id(&person)?;
            let etype: EventType = event_type
                .parse()
                .unwrap_or(EventType::Other(event_type.clone()));
            let event_date = if let Some(ref d) = date {
                Some(parse_event_date(d, &qualifier, date2.as_deref())?)
            } else {
                None
            };
            let event = if let Some(id) = place_id {
                app.add_event_at_place(
                    pid,
                    etype,
                    event_date,
                    Some(app.resolve_place_id(&id)?),
                    notes.as_deref(),
                )?
            } else {
                app.add_event(pid, etype, event_date, place.as_deref(), notes.as_deref())?
            };
            println!(
                "{} {} {}",
                "Added:".green().bold(),
                event.event_type.to_string().bright_cyan(),
                format!("({})", event.id).bright_black()
            );
        }

        EventCommands::List { person } => {
            let pid = app.resolve_person_id(&person)?;
            let events = app.list_events_for_person(&pid)?;
            if events.is_empty() {
                println!("{}", "No events for this person.".bright_black());
            } else {
                println!(
                    "{}\n",
                    format!("  {} event(s)  ", events.len())
                        .bold()
                        .bright_cyan()
                        .on_black()
                );
                for e in &events {
                    let date_str = e.date.as_ref().map(|d| d.to_string()).unwrap_or_default();
                    let place_str = e
                        .place_id
                        .as_ref()
                        .and_then(|pid| app.get_place(pid).ok())
                        .map(|pl| format!(" @ {}", pl.name.green()))
                        .unwrap_or_default();
                    print!(
                        "  {} {}",
                        e.id.to_string().bright_black(),
                        e.event_type.to_string().bright_cyan()
                    );
                    if !date_str.is_empty() {
                        print!(": {}", date_str.yellow());
                    }
                    println!("{}", place_str);
                }
            }
        }

        EventCommands::Show { id } => {
            let eid = app.resolve_event_id(&id)?;
            let e = app.get_event(&eid)?;
            println!("{} {}", "ID:   ".cyan(), e.id.to_string().bright_black());
            println!(
                "{} {}",
                "Type: ".cyan(),
                e.event_type.to_string().bright_cyan()
            );
            if let Some(ref d) = e.date {
                println!("{} {}", "Date: ".cyan(), d.to_string().yellow());
            }
            if let Some(ref pid) = e.place_id {
                if let Ok(pl) = app.get_place(pid) {
                    println!("{} {}", "Place:".cyan(), pl.name.green());
                }
            }
            if let Some(ref n) = e.notes {
                println!("{} {}", "Notes:".cyan(), n);
            }
            let citations = app.list_citations_for_event(&eid)?;
            if !citations.is_empty() {
                println!(
                    "\n{}",
                    format!("Citations ({}):", citations.len()).cyan().bold()
                );
                for c in &citations {
                    let src_title = app
                        .get_source(&c.source_id)
                        .map(|s| s.title)
                        .unwrap_or_else(|_| "?".to_string());
                    let conf = format_confidence(&c.confidence);
                    println!(
                        "  {} {} {} {} {}",
                        c.id.to_string().bright_black(),
                        src_title.bold(),
                        "|".bright_black(),
                        c.page.as_deref().unwrap_or("no page").bright_black(),
                        format_args!("conf: {}", conf)
                    );
                }
            }
        }

        EventCommands::Update {
            id,
            event_type,
            date,
            qualifier,
            date2,
            clear_date,
            place,
            notes,
        } => {
            let eid = app.resolve_event_id(&id)?;
            let mut event = app.get_event(&eid)?;
            if let Some(ref et) = event_type {
                event.event_type = et.parse().unwrap_or(EventType::Other(et.clone()));
            }
            if clear_date {
                event.date = None;
            } else if let Some(ref d) = date {
                event.date = Some(parse_event_date(d, &qualifier, date2.as_deref())?);
            }
            if let Some(ref place_name) = place {
                event.place_id = Some(app.find_or_create_place(place_name)?);
            }
            if let Some(n) = notes {
                event.notes = Some(n);
            }
            app.update_event(event)?;
            println!("{} {}", "Updated:".green().bold(), id.bright_black());
        }

        EventCommands::Delete { id } => {
            let eid = app.resolve_event_id(&id)?;
            app.delete_event(&eid)?;
            println!("{} {}", "Deleted:".yellow().bold(), id.bright_black());
        }
    }
    Ok(())
}

fn format_confidence(conf: &kinforge_core::models::ConfidenceLevel) -> String {
    use kinforge_core::models::ConfidenceLevel;
    let s = conf.to_string();
    match conf {
        ConfidenceLevel::Direct => s.bright_green().bold().to_string(),
        ConfidenceLevel::Primary => s.green().to_string(),
        ConfidenceLevel::Secondary => s.yellow().to_string(),
        ConfidenceLevel::Questionable => s.red().to_string(),
        ConfidenceLevel::Unreliable => s.bright_red().bold().to_string(),
    }
}

#[cfg(test)]
mod precision_tests {
    use super::*;

    #[test]
    fn cli_partial_and_original_dates_are_not_fabricated() {
        assert_eq!(
            parse_event_date("1837", "exact", None).unwrap(),
            EventDate::Verbatim("1837".into())
        );
        assert_eq!(
            parse_event_date("1837-12", "approximate", None).unwrap(),
            EventDate::Verbatim("ABT DEC 1837".into())
        );
        assert_eq!(
            parse_event_date("1836", "between", Some("1838")).unwrap(),
            EventDate::Verbatim("BET 1836 AND 1838".into())
        );
        assert_eq!(
            parse_event_date("@#DJULIAN@ 10 DEC 1837", "verbatim", None).unwrap(),
            EventDate::Verbatim("@#DJULIAN@ 10 DEC 1837".into())
        );
        assert!(parse_event_date("1837-02-30", "exact", None).is_err());
        assert!(parse_event_date("1837-12-11", "between", Some("1837-12-10")).is_err());
    }
}
