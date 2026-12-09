use anyhow::Result;
use clap::Subcommand;
use colored::Colorize;
use kinforge_app::Application;
use kinforge_core::models::{TaskPriority, TaskStatus};
use kinforge_query::{EventQuery, PersonQuery, SourceQuery};

#[derive(Subcommand)]
pub enum SearchCommands {
    /// Search people by name and/or sex
    People {
        /// Match against any part of the full name
        #[arg(long)]
        name: Option<String>,
        /// Match given (first) name
        #[arg(long)]
        given: Option<String>,
        /// Match surname (last name)
        #[arg(long)]
        surname: Option<String>,
        /// Filter by sex: male, female, unknown
        #[arg(long)]
        sex: Option<String>,
        /// Earliest birth year (inclusive)
        #[arg(long)]
        birth_year_from: Option<i32>,
        /// Latest birth year (inclusive)
        #[arg(long)]
        birth_year_to: Option<i32>,
    },
    /// Search sources by title, author, and/or year range
    Sources {
        /// Title fragment to search
        #[arg(long)]
        title: Option<String>,
        /// Author fragment to search
        #[arg(long)]
        author: Option<String>,
        /// Earliest year (use with --to-year)
        #[arg(long)]
        from_year: Option<i32>,
        /// Latest year (use with --from-year)
        #[arg(long)]
        to_year: Option<i32>,
    },
    /// Search person notes and event notes for a keyword
    Notes { query: String },
    /// Search events by place name, event type, and/or person
    Events {
        /// Place name fragment to search
        #[arg(long)]
        place: Option<String>,
        /// Event type filter (birth, death, marriage, etc.)
        #[arg(long)]
        event_type: Option<String>,
        /// Filter to a specific person (ID or short prefix)
        #[arg(long)]
        person: Option<String>,
        /// Earliest event year (inclusive)
        #[arg(long)]
        from_year: Option<i32>,
        /// Latest event year (inclusive)
        #[arg(long)]
        to_year: Option<i32>,
    },
    /// Search citations by source title fragment
    Citations {
        /// Source title fragment
        #[arg(long)]
        source: Option<String>,
    },
    /// Full-text search across all names, notes, source titles, and place names
    Fulltext {
        /// Search query (FTS5 syntax: word, phrase "in quotes", prefix*, OR, NOT)
        query: String,
        /// Number of matching text fragments in this page (1-1000)
        #[arg(long, default_value_t = 100, value_parser = clap::value_parser!(u32).range(1..=1000))]
        limit: u32,
        /// Zero-based offset into relevance-ranked matching fragments
        #[arg(long, default_value_t = 0)]
        offset: u64,
    },
    /// Search research tasks by description keyword, status, priority, or linked person
    Tasks {
        /// Match against any part of the task description (case-insensitive)
        #[arg(long)]
        query: Option<String>,
        /// Filter by status: pending, in-progress, done
        #[arg(long)]
        status: Option<String>,
        /// Filter by priority: low, medium, high
        #[arg(long)]
        priority: Option<String>,
        /// Filter to tasks linked to a specific person (ID or prefix)
        #[arg(long)]
        person: Option<String>,
    },
}

pub fn handle(cmd: SearchCommands, app: &Application) -> Result<()> {
    match cmd {
        SearchCommands::People {
            name,
            given,
            surname,
            sex,
            birth_year_from,
            birth_year_to,
        } => {
            if name.is_none()
                && given.is_none()
                && surname.is_none()
                && sex.is_none()
                && birth_year_from.is_none()
                && birth_year_to.is_none()
            {
                println!(
                    "{}",
                    "Provide at least one filter: --name, --given, --surname, --sex, or --birth-year-from/--birth-year-to.".yellow()
                );
                return Ok(());
            }
            let mut q = PersonQuery::new();
            if let Some(ref n) = name {
                q = q.name_contains(n.as_str());
            }
            if let Some(ref g) = given {
                q = q.given_contains(g.as_str());
            }
            if let Some(ref s) = surname {
                q = q.surname_contains(s.as_str());
            }
            if let Some(ref s) = sex {
                q = q.sex(s.parse()?);
            }
            let mut results = q.run(app.database())?;

            // Apply birth-year range filter via EventQuery
            if birth_year_from.is_some() || birth_year_to.is_some() {
                let mut eq = EventQuery::new().of_type(kinforge_core::models::EventType::Birth);
                if let Some(f) = birth_year_from {
                    eq = eq.from_year(f);
                }
                if let Some(t) = birth_year_to {
                    eq = eq.to_year(t);
                }
                let birth_events = eq.run(app.database())?;
                let valid_ids: std::collections::HashSet<_> =
                    birth_events.iter().map(|e| &e.person_id).collect();
                if name.is_none() && given.is_none() && surname.is_none() && sex.is_none() {
                    // No name/sex filter: return all people with matching birth year
                    results = app.list_people()?;
                }
                results.retain(|p| valid_ids.contains(&p.id));
            }
            if results.is_empty() {
                println!("{}", "No matching people.".bright_black());
            } else {
                println!(
                    "{}\n",
                    format!("  {} result(s)  ", results.len())
                        .bold()
                        .bright_cyan()
                        .on_black()
                );
                for p in &results {
                    let birth_str = if birth_year_from.is_some() || birth_year_to.is_some() {
                        let dates: Vec<_> = app
                            .list_events_for_person(&p.id)?
                            .into_iter()
                            .filter(|e| e.event_type == kinforge_core::models::EventType::Birth)
                            .filter_map(|e| e.date)
                            .filter(|d| d.overlaps_years(birth_year_from, birth_year_to))
                            .map(|d| d.to_string())
                            .collect();
                        format!(" b.{}", dates.join(" | "))
                    } else {
                        String::new()
                    };
                    println!(
                        "  {} {} {}{}",
                        p.id.to_string().bright_black(),
                        p.display_name().bold(),
                        format!("({})", p.sex).bright_black(),
                        birth_str.yellow()
                    );
                }
            }
        }

        SearchCommands::Sources {
            title,
            author,
            from_year,
            to_year,
        } => {
            if title.is_none() && author.is_none() && from_year.is_none() && to_year.is_none() {
                println!(
                    "{}",
                    "Provide at least one filter: --title, --author, or --from-year/--to-year."
                        .yellow()
                );
                return Ok(());
            }
            let mut q = SourceQuery::new();
            if let Some(ref t) = title {
                q = q.title_contains(t.as_str());
            }
            if let Some(ref a) = author {
                q = q.author_contains(a.as_str());
            }
            if from_year.is_some() || to_year.is_some() {
                let f = from_year.unwrap_or(i32::MIN);
                let t = to_year.unwrap_or(i32::MAX);
                if f > t {
                    anyhow::bail!("Invalid source year range");
                }
                q = q.year_range(f, t);
            }
            let results = q.run(app.database())?;
            if results.is_empty() {
                println!("{}", "No matching sources.".bright_black());
            } else {
                println!(
                    "{}\n",
                    format!("  {} result(s)  ", results.len())
                        .bold()
                        .bright_cyan()
                        .on_black()
                );
                for s in &results {
                    let year = s
                        .year
                        .map(|y| format!(" {}", format!("({})", y).yellow()))
                        .unwrap_or_default();
                    let author_str = s
                        .author
                        .as_deref()
                        .map(|a| format!(" {}", format!("— {}", a).bright_black()))
                        .unwrap_or_default();
                    println!(
                        "  {} {}{}{}",
                        s.id.to_string().bright_black(),
                        s.title.bold(),
                        year,
                        author_str
                    );
                }
            }
        }

        SearchCommands::Notes { query } => {
            let results = app.search_notes(&query)?;
            if results.is_empty() {
                println!(
                    "{} \u{2018}{}\u{2019}",
                    "No notes matching".bright_black(),
                    query.yellow()
                );
            } else {
                println!(
                    "{}\n",
                    format!("  {} match(es)  ", results.len())
                        .bold()
                        .bright_cyan()
                        .on_black()
                );
                for m in &results {
                    println!(
                        "  {} {} {} {}",
                        m.kind.bright_cyan(),
                        m.id.bright_black(),
                        "\u{2014}".bright_black(),
                        m.label.bold()
                    );
                    let excerpt = truncate_notes(&m.notes, 120);
                    println!("    {}", excerpt.bright_black());
                }
            }
        }

        SearchCommands::Events {
            place,
            event_type,
            person,
            from_year,
            to_year,
        } => {
            if place.is_none()
                && event_type.is_none()
                && person.is_none()
                && from_year.is_none()
                && to_year.is_none()
            {
                println!(
                    "{}",
                    "Provide --place, --event-type, --person, and/or --from-year/--to-year."
                        .yellow()
                );
                return Ok(());
            }
            let mut q = EventQuery::new();
            if let Some(ref p) = place {
                q = q.place_contains(p.as_str());
            }
            if let Some(ref et) = event_type {
                let parsed: kinforge_core::models::EventType = et
                    .parse()
                    .unwrap_or(kinforge_core::models::EventType::Other(et.clone()));
                q = q.of_type(parsed);
            }
            if let Some(ref person_input) = person {
                let pid = app.resolve_person_id(person_input)?;
                q = q.for_person(pid);
            }
            if let Some(f) = from_year {
                q = q.from_year(f);
            }
            if let Some(t) = to_year {
                q = q.to_year(t);
            }
            let events = q.run(app.database())?;
            if events.is_empty() {
                println!("{}", "No matching events.".bright_black());
            } else {
                println!(
                    "{}\n",
                    format!("  {} event(s)  ", events.len())
                        .bold()
                        .bright_cyan()
                        .on_black()
                );
                for e in &events {
                    let person_name = app
                        .get_person(&e.person_id)
                        .map(|p| p.display_name())
                        .unwrap_or_else(|_| e.person_id.to_string());
                    let date_str = e
                        .date
                        .as_ref()
                        .map(|d| format!(" {}", d.to_string().yellow()))
                        .unwrap_or_default();
                    let place_str = e
                        .place_id
                        .as_ref()
                        .and_then(|pid| app.get_place(pid).ok())
                        .map(|pl| format!(" @ {}", pl.name.green()))
                        .unwrap_or_default();
                    println!(
                        "  {} {} {}{}{} {}",
                        e.id.to_string().bright_black(),
                        e.event_type.to_string().bright_cyan(),
                        "\u{2014}".bright_black(),
                        person_name.bold(),
                        date_str,
                        place_str
                    );
                }
            }
        }

        SearchCommands::Citations { source } => {
            if source.is_none() {
                println!(
                    "{}",
                    "Provide --source <title fragment> to search citations.".yellow()
                );
                return Ok(());
            }
            let filter = source.as_deref().unwrap_or("").to_lowercase();
            let all_sources = app.list_sources()?;
            let matching_sources: Vec<_> = all_sources
                .iter()
                .filter(|s| s.title.to_lowercase().contains(&filter))
                .collect();

            if matching_sources.is_empty() {
                println!("{}", "No sources match that title fragment.".bright_black());
                return Ok(());
            }

            let mut total = 0usize;
            let mut out_lines: Vec<String> = Vec::new();

            for src in &matching_sources {
                let citations = app.list_citations_for_source(&src.id)?;
                if citations.is_empty() {
                    continue;
                }
                out_lines.push(format!(
                    "\n{} {}",
                    src.title.bold(),
                    src.id.to_string().bright_black()
                ));
                for c in &citations {
                    let event_label = app
                        .get_event(&c.event_id)
                        .ok()
                        .map(|e| {
                            let person_name = app
                                .get_person(&e.person_id)
                                .map(|p| p.display_name())
                                .unwrap_or_else(|_| e.person_id.to_string());
                            format!("{} \u{2014} {}", person_name, e.event_type)
                        })
                        .unwrap_or_else(|| "?".to_string());
                    let conf = fmt_confidence(&c.confidence);
                    let page_str = c
                        .page
                        .as_deref()
                        .map(|p| format!(" p.{}", p.yellow()))
                        .unwrap_or_default();
                    out_lines.push(format!(
                        "  {} {} {}{}",
                        c.id.to_string().bright_black(),
                        event_label.bold(),
                        conf,
                        page_str
                    ));
                    total += 1;
                }
            }

            if total == 0 {
                println!(
                    "{}",
                    "No citations found for matching sources.".bright_black()
                );
            } else {
                println!(
                    "{}\n",
                    format!("  {} citation(s)  ", total)
                        .bold()
                        .bright_cyan()
                        .on_black()
                );
                for line in &out_lines {
                    println!("{}", line);
                }
            }
        }

        SearchCommands::Fulltext {
            query,
            limit,
            offset,
        } => {
            let page = app.search_fulltext_page(&query, limit, offset)?;
            if page.total == 0 {
                println!("{} '{}'", "No results for".bright_black(), query.yellow());
                return Ok(());
            }
            if page.results.is_empty() {
                println!(
                    "Offset {} is past the {} matching text fragments.",
                    offset, page.total
                );
                return Ok(());
            }
            let end = page.offset + page.results.len() as u64;
            println!(
                "{}\n",
                format!(
                    "  Matching fragments {}-{} of {} for '{}' ",
                    page.offset + 1,
                    end,
                    page.total,
                    query
                )
                .bold()
                .bright_cyan()
                .on_black()
            );
            if end < page.total {
                println!(
                    "Next page: --offset {end} --limit {limit} (results may change after edits)"
                );
            }
            for r in &page.results {
                let entity_label = resolve_entity_label(app, &r.entity_type, &r.entity_id);
                println!(
                    "  {} {} {}",
                    r.entity_type.cyan(),
                    r.entity_id.get(..8).unwrap_or(&r.entity_id).bright_black(),
                    entity_label.bold()
                );
                let snippet = truncate_notes(&r.snippet, 100);
                println!("    {}", snippet.bright_black());
            }
        }

        SearchCommands::Tasks {
            query,
            status,
            priority,
            person,
        } => {
            if query.is_none() && status.is_none() && priority.is_none() && person.is_none() {
                println!(
                    "{}",
                    "Provide at least one filter: --query, --status, --priority, or --person."
                        .yellow()
                );
                return Ok(());
            }

            let mut tasks = if let Some(ref p) = person {
                let pid = app.resolve_person_id(p)?;
                app.list_tasks_for_person(&pid)?
            } else {
                app.list_tasks()?
            };

            if let Some(ref s) = status {
                let filter: TaskStatus = s.parse()?;
                tasks.retain(|t| t.status == filter);
            }
            if let Some(ref p) = priority {
                let filter: TaskPriority = p.parse()?;
                tasks.retain(|t| t.priority == filter);
            }
            if let Some(ref q) = query {
                let q_lower = q.to_lowercase();
                tasks.retain(|t| t.description.to_lowercase().contains(&q_lower));
            }

            if tasks.is_empty() {
                println!("{}", "No matching tasks.".bright_black());
            } else {
                println!(
                    "{}\n",
                    format!("  {} task(s)  ", tasks.len())
                        .bold()
                        .bright_cyan()
                        .on_black()
                );
                for t in &tasks {
                    let status_str = match t.status {
                        TaskStatus::Pending => "[ ]".bright_black(),
                        TaskStatus::InProgress => "[~]".yellow(),
                        TaskStatus::Done => "[✓]".green(),
                    };
                    let prio_str = match t.priority {
                        TaskPriority::High => "HIGH ".red().bold(),
                        TaskPriority::Medium => "MED  ".yellow(),
                        TaskPriority::Low => "LOW  ".bright_black(),
                    };
                    let person_str = t
                        .person_id
                        .as_ref()
                        .and_then(|pid| app.get_person(pid).ok())
                        .map(|p| format!("  ({})", p.display_name().bright_black()))
                        .unwrap_or_default();
                    println!(
                        "  {} {} {} {}{}",
                        status_str,
                        prio_str,
                        t.id.as_str()[..8].bright_black(),
                        t.description.bold(),
                        person_str
                    );
                }
            }
        }
    }
    Ok(())
}

fn resolve_entity_label(app: &Application, entity_type: &str, entity_id: &str) -> String {
    match entity_type {
        "person" => {
            if let Ok(pid) = kinforge_core::models::PersonId::from_str(entity_id) {
                app.get_person(&pid)
                    .map(|p| p.display_name())
                    .unwrap_or_else(|_| entity_id.to_string())
            } else {
                entity_id.to_string()
            }
        }
        "event" => {
            if let Ok(eid) = kinforge_core::models::EventId::from_str(entity_id) {
                app.get_event(&eid)
                    .map(|e| {
                        let pname = app
                            .get_person(&e.person_id)
                            .map(|p| p.display_name())
                            .unwrap_or_default();
                        format!("{} — {}", pname, e.event_type)
                    })
                    .unwrap_or_else(|_| entity_id.to_string())
            } else {
                entity_id.to_string()
            }
        }
        "source" => {
            if let Ok(sid) = kinforge_core::models::SourceId::from_str(entity_id) {
                app.get_source(&sid)
                    .map(|s| s.title.clone())
                    .unwrap_or_else(|_| entity_id.to_string())
            } else {
                entity_id.to_string()
            }
        }
        "place" => {
            if let Ok(pid) = kinforge_core::models::PlaceId::from_str(entity_id) {
                app.get_place(&pid)
                    .map(|p| p.name.clone())
                    .unwrap_or_else(|_| entity_id.to_string())
            } else {
                entity_id.to_string()
            }
        }
        _ => entity_id.to_string(),
    }
}

fn fmt_confidence(conf: &kinforge_core::models::ConfidenceLevel) -> String {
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

fn truncate_notes(s: &str, max_chars: usize) -> String {
    let single_line: String = s.chars().map(|c| if c == '\n' { ' ' } else { c }).collect();
    if single_line.chars().count() <= max_chars {
        single_line
    } else {
        let truncated: String = single_line.chars().take(max_chars).collect();
        format!("{}\u{2026}", truncated)
    }
}
