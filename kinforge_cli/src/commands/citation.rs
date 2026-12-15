use anyhow::Result;
use clap::Subcommand;
use colored::Colorize;
use kinforge_app::Application;
use kinforge_core::models::ConfidenceLevel;

#[derive(Subcommand)]
pub enum CitationCommands {
    /// Add a citation linking a source to an event
    Add {
        #[arg(long)]
        source: String,
        #[arg(long)]
        event: String,
        #[arg(long)]
        page: Option<String>,
        #[arg(long, default_value = "secondary")]
        confidence: String,
        #[arg(long)]
        notes: Option<String>,
    },
    /// Copy a reviewed citation to a different event (new independent record).
    Reuse {
        id: String,
        #[arg(long)]
        event: String,
        /// Explicit destination-specific confidence; never inferred.
        #[arg(long)]
        confidence: String,
    },
    /// Show a single citation's details
    Show { id: String },
    /// List citations for an event
    List { event: String },
    /// Update a citation's page or confidence
    Update {
        id: String,
        #[arg(long)]
        page: Option<String>,
        #[arg(long)]
        confidence: Option<String>,
        #[arg(long)]
        notes: Option<String>,
    },
    /// Delete a citation
    Delete { id: String },
}

fn fmt_confidence(conf: &ConfidenceLevel) -> String {
    let s = conf.to_string();
    match conf {
        ConfidenceLevel::Direct => s.bright_green().bold().to_string(),
        ConfidenceLevel::Primary => s.green().to_string(),
        ConfidenceLevel::Secondary => s.yellow().to_string(),
        ConfidenceLevel::Questionable => s.red().to_string(),
        ConfidenceLevel::Unreliable => s.bright_red().bold().to_string(),
    }
}

pub fn handle(cmd: CitationCommands, app: &Application) -> Result<()> {
    match cmd {
        CitationCommands::Add {
            source,
            event,
            page,
            confidence,
            notes,
        } => {
            let sid = app.resolve_source_id(&source)?;
            let eid = app.resolve_event_id(&event)?;
            let conf: ConfidenceLevel = confidence.parse()?;
            let citation = app.add_citation(sid, eid, page.as_deref(), conf, notes.as_deref())?;
            println!(
                "{} {}",
                "Added citation:".green().bold(),
                citation.id.to_string().bright_black()
            );
        }

        CitationCommands::Reuse {
            id,
            event,
            confidence,
        } => {
            // Require exact identities for reuse, never an empty or ambiguous prefix.
            let template = app.get_citation(&kinforge_core::models::CitationId::from_str(&id)?)?;
            let destination = app.get_event(&kinforge_core::models::EventId::from_str(&event)?)?;
            let result = app.reuse_citation_checked(
                &template,
                &destination,
                template.page.as_deref(),
                confidence.parse()?,
                template.notes.as_deref(),
            )?;
            println!(
                "Reused citation {} as {} on event {}",
                template.id, result.id, destination.id
            );
        }
        CitationCommands::Show { id } => {
            let cid = app.resolve_citation_id(&id)?;
            let c = app.get_citation(&cid)?;
            let src = app
                .get_source(&c.source_id)
                .map(|s| s.title)
                .unwrap_or_else(|_| "?".to_string());
            let event_label = app
                .get_event(&c.event_id)
                .map(|e| e.event_type.to_string())
                .unwrap_or_else(|_| "?".to_string());
            println!(
                "{} {}",
                "ID:        ".cyan(),
                c.id.to_string().bright_black()
            );
            println!("{} {}", "Source:    ".cyan(), src.bold());
            println!(
                "{} {}",
                "Source ID: ".cyan(),
                c.source_id.to_string().bright_black()
            );
            println!("{} {}", "Event:     ".cyan(), event_label.bright_cyan());
            println!(
                "{} {}",
                "Event ID:  ".cyan(),
                c.event_id.to_string().bright_black()
            );
            if let Some(ref p) = c.page {
                println!("{} {}", "Page:      ".cyan(), p.yellow());
            }
            println!("{} {}", "Confidence:".cyan(), fmt_confidence(&c.confidence));
            if let Some(ref n) = c.notes {
                println!("{} {}", "Notes:     ".cyan(), n);
            }
        }

        CitationCommands::List { event } => {
            let eid = app.resolve_event_id(&event)?;
            let citations = app.list_citations_for_event(&eid)?;
            if citations.is_empty() {
                println!("{}", "No citations for this event.".bright_black());
            } else {
                println!(
                    "{}\n",
                    format!("  {} citation(s)  ", citations.len())
                        .bold()
                        .bright_cyan()
                        .on_black()
                );
                for c in &citations {
                    let src_title = app
                        .get_source(&c.source_id)
                        .map(|s| s.title)
                        .unwrap_or_else(|_| "?".to_string());
                    println!(
                        "  {} {} {} {} {}",
                        c.id.to_string().bright_black(),
                        src_title.bold(),
                        "|".bright_black(),
                        c.page.as_deref().unwrap_or("no page").bright_black(),
                        format_args!("conf: {}", fmt_confidence(&c.confidence))
                    );
                }
            }
        }

        CitationCommands::Update {
            id,
            page,
            confidence,
            notes,
        } => {
            let cid = app.resolve_citation_id(&id)?;
            let mut citation = app.get_citation(&cid)?;
            if let Some(p) = page {
                citation.page = Some(p);
            }
            if let Some(c) = confidence {
                citation.confidence = c.parse()?;
            }
            if let Some(n) = notes {
                citation.notes = Some(n);
            }
            app.update_citation(citation)?;
            println!("{} {}", "Updated:".green().bold(), id.bright_black());
        }

        CitationCommands::Delete { id } => {
            let cid = app.resolve_citation_id(&id)?;
            app.delete_citation(&cid)?;
            println!("{} {}", "Deleted:".yellow().bold(), id.bright_black());
        }
    }
    Ok(())
}
