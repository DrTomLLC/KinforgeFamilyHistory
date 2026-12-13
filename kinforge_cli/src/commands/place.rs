use anyhow::Result;
use clap::Subcommand;
use colored::Colorize;
use kinforge_app::Application;
use kinforge_core::{
    calendar::CivilDate,
    models::{
        locality_assertion::{locality_search_key, LocalityEvidenceSearch},
        LocalityAssertion, LocalityAssertionId, LocalityValue,
    },
};

#[derive(Subcommand)]
pub enum PlaceCommands {
    /// Add a place
    Add {
        #[arg(long)]
        name: String,
        #[arg(long)]
        latitude: Option<f64>,
        #[arg(long)]
        longitude: Option<f64>,
        /// UUID of the parent place (e.g. a county that contains this town)
        #[arg(long)]
        parent: Option<String>,
    },
    /// List all places
    List,
    /// Search places by name (case-insensitive substring)
    Search { query: String },
    /// Show a place
    Show { id: String },
    /// Append a separately sourced alternate locality name.
    AddAlias {
        id: String,
        #[arg(long)]
        name: String,
        #[arg(long)]
        language: Option<String>,
        #[arg(long)]
        from: Option<String>,
        #[arg(long)]
        to: Option<String>,
        #[arg(long)]
        provenance: String,
        #[arg(long)]
        notes: Option<String>,
    },
    /// Append separately sourced coordinates without altering the recorded position.
    AddCoordinateAssertion {
        id: String,
        #[arg(long, allow_hyphen_values = true)]
        latitude: f64,
        #[arg(long, allow_hyphen_values = true)]
        longitude: f64,
        #[arg(long)]
        uncertainty_metres: Option<f64>,
        #[arg(long)]
        from: Option<String>,
        #[arg(long)]
        to: Option<String>,
        #[arg(long)]
        provenance: String,
        #[arg(long)]
        notes: Option<String>,
    },
    /// Search separately sourced alternate names.
    SearchAliases {
        query: String,
        /// Filter by civil date; incomplete bounds remain explicitly possible matches.
        #[arg(long)]
        on: Option<String>,
    },
    /// Search sourced historical jurisdictions, without inferring place identity.
    SearchJurisdictions {
        query: String,
        /// Filter by inclusive recorded civil-date bounds.
        #[arg(long)]
        on: Option<String>,
    },
    /// Update a place's name, coordinates, or parent
    Update {
        id: String,
        #[arg(long)]
        name: Option<String>,
        #[arg(long)]
        latitude: Option<f64>,
        #[arg(long)]
        longitude: Option<f64>,
        /// Set or change the parent place UUID or short prefix
        #[arg(long)]
        parent: Option<String>,
    },
    /// List all sub-places (children) of a place
    Children { id: String },
    /// Delete a place
    Delete { id: String },
}

fn optional_date(s: Option<String>) -> Result<Option<CivilDate>> {
    s.map(|s| CivilDate::parse_iso(&s).map_err(anyhow::Error::msg))
        .transpose()
}

pub fn handle(cmd: PlaceCommands, app: &Application) -> Result<()> {
    match cmd {
        PlaceCommands::Add {
            name,
            latitude,
            longitude,
            parent,
        } => {
            let parent_id = parent
                .as_deref()
                .map(|p| app.resolve_place_id(p))
                .transpose()?;
            let place = app.add_place(&name, latitude, longitude, parent_id)?;
            println!(
                "{} {} {}",
                "Added:".green().bold(),
                place.name.bold(),
                format!("({})", place.id).bright_black()
            );
        }

        PlaceCommands::AddAlias {
            id,
            name,
            language,
            from,
            to,
            provenance,
            notes,
        } => {
            let place = app.get_place(&app.resolve_place_id(&id)?)?;
            let record = LocalityAssertion {
                id: LocalityAssertionId::new(),
                place_id: place.id.clone(),
                value: LocalityValue::Name {
                    text: name,
                    language,
                },
                from: optional_date(from)?,
                to: optional_date(to)?,
                provenance,
                notes,
            };
            app.add_locality_assertion(&place, &record)?;
            println!("Added locality assertion {}", record.id);
        }
        PlaceCommands::AddCoordinateAssertion {
            id,
            latitude,
            longitude,
            uncertainty_metres,
            from,
            to,
            provenance,
            notes,
        } => {
            let place = app.get_place(&app.resolve_place_id(&id)?)?;
            let record = LocalityAssertion {
                id: LocalityAssertionId::new(),
                place_id: place.id.clone(),
                value: LocalityValue::Coordinates {
                    latitude,
                    longitude,
                    uncertainty_metres,
                },
                from: optional_date(from)?,
                to: optional_date(to)?,
                provenance,
                notes,
            };
            app.add_locality_assertion(&place, &record)?;
            println!("Added locality assertion {}", record.id);
        }
        PlaceCommands::SearchAliases { query, on } => {
            let date = optional_date(on)?;
            let search = LocalityEvidenceSearch::new(&query)?;
            for record in app.database().list_locality_assertions()? {
                if matches!(&record.value, LocalityValue::Name{text,..}
                    if search.matches_alias(&record, &locality_search_key(text), date))
                {
                    let place = app.get_place(&record.place_id)?;
                    println!(
                        "{} | {} | {} | {} | Source: {} | Assertion: {}{}",
                        place.id,
                        place.name,
                        record.description(),
                        record.recorded_period(),
                        record.provenance,
                        record.id,
                        date.map(|d| format!(" | {}", record.date_coverage(d).label()))
                            .unwrap_or_default()
                    );
                }
            }
        }
        PlaceCommands::SearchJurisdictions { query, on } => {
            let date = optional_date(on)?;
            let search = LocalityEvidenceSearch::new(&query)?;
            for record in app.database().list_jurisdictions()? {
                if search.matches_jurisdiction(&record, &locality_search_key(&record.name), date) {
                    let place = app.get_place(&record.place_id)?;
                    println!(
                        "{} | {} | {}: {} | {} to {} | Source: {} | Assertion: {}{}",
                        place.id,
                        place.name,
                        record.category,
                        record.name,
                        record.from,
                        record.to,
                        record.provenance,
                        record.id,
                        date.map(|_| " | Within recorded bounds")
                            .unwrap_or_default()
                    );
                }
            }
        }
        PlaceCommands::List => {
            let places = app.list_places()?;
            if places.is_empty() {
                println!("{}", "No places in database.".bright_black());
            } else {
                println!(
                    "{}\n",
                    format!("  {} place(s)  ", places.len())
                        .bold()
                        .bright_cyan()
                        .on_black()
                );
                for p in &places {
                    let coords = match (p.latitude, p.longitude) {
                        (Some(lat), Some(lon)) => {
                            format!(" {}", format!("({:.4}, {:.4})", lat, lon).bright_black())
                        }
                        _ => String::new(),
                    };
                    let parent_str = p
                        .parent_id
                        .as_ref()
                        .and_then(|pid| app.get_place(pid).ok())
                        .map(|parent| format!(" {}", format!("in: {}", parent.name).bright_black()))
                        .unwrap_or_default();
                    println!(
                        "  {} {}{}{}",
                        p.id.to_string().bright_black(),
                        p.name.bold(),
                        coords,
                        parent_str
                    );
                }
            }
        }

        PlaceCommands::Search { query } => {
            let lower = query.to_lowercase();
            let places = app.list_places()?;
            let matches: Vec<_> = places
                .iter()
                .filter(|p| p.name.to_lowercase().contains(&lower))
                .collect();
            if matches.is_empty() {
                println!(
                    "{}",
                    format!("No places matching '{}'.", query).bright_black()
                );
            } else {
                println!(
                    "{}\n",
                    format!("  {} match(es)  ", matches.len())
                        .bold()
                        .bright_cyan()
                        .on_black()
                );
                for p in &matches {
                    let coords = match (p.latitude, p.longitude) {
                        (Some(lat), Some(lon)) => {
                            format!(" {}", format!("({:.4}, {:.4})", lat, lon).bright_black())
                        }
                        _ => String::new(),
                    };
                    println!(
                        "  {} {}{}",
                        p.id.to_string().bright_black(),
                        p.name.bold(),
                        coords
                    );
                }
            }
        }

        PlaceCommands::Show { id } => {
            let pid = app.resolve_place_id(&id)?;
            let p = app.get_place(&pid)?;
            println!("{} {}", "ID:  ".cyan(), p.id.to_string().bright_black());
            println!("{} {}", "Name:".cyan(), p.name.bold());
            if let (Some(lat), Some(lon)) = (p.latitude, p.longitude) {
                println!(
                    "{} {}, {}",
                    "Coords:".cyan(),
                    lat.to_string().yellow(),
                    lon.to_string().yellow()
                );
            }
            for record in app.database().list_locality_assertions_for_place(&pid)? {
                println!(
                    "{} | {} | {} | Source: {}",
                    record.id,
                    record.description(),
                    record.recorded_period(),
                    record.provenance
                );
                if let Some(notes) = record.notes {
                    println!("Notes: {notes}");
                }
            }
            if let Some(ref parent_id) = p.parent_id {
                let parent_name = app
                    .get_place(parent_id)
                    .map(|pp| pp.name)
                    .unwrap_or_else(|_| parent_id.to_string());
                println!(
                    "{} {} {}",
                    "Part of:".cyan(),
                    parent_name.bold(),
                    format!("({})", parent_id).bright_black()
                );
            }
        }

        PlaceCommands::Update {
            id,
            name,
            latitude,
            longitude,
            parent,
        } => {
            let pid = app.resolve_place_id(&id)?;
            let original = app.get_place(&pid)?;
            let mut place = original.clone();
            if let Some(n) = name {
                place.name = n;
            }
            if let Some(lat) = latitude {
                place.latitude = Some(lat);
            }
            if let Some(lon) = longitude {
                place.longitude = Some(lon);
            }
            if let Some(ref p) = parent {
                place.parent_id = Some(app.resolve_place_id(p)?);
            }
            app.update_place_checked(&original, place)?;
            println!("{} {}", "Updated:".green().bold(), id.bright_black());
        }

        PlaceCommands::Children { id } => {
            let pid = app.resolve_place_id(&id)?;
            let parent = app.get_place(&pid)?;
            let all = app.list_places()?;
            let children: Vec<_> = all
                .iter()
                .filter(|p| p.parent_id.as_ref() == Some(&pid))
                .collect();
            if children.is_empty() {
                println!(
                    "{} {}",
                    "No sub-places under".bright_black(),
                    parent.name.bold()
                );
            } else {
                println!(
                    "{}\n",
                    format!("  {} sub-place(s) under {}  ", children.len(), parent.name)
                        .bold()
                        .bright_cyan()
                        .on_black()
                );
                for p in &children {
                    let coords = match (p.latitude, p.longitude) {
                        (Some(lat), Some(lon)) => {
                            format!(" {}", format!("({:.4}, {:.4})", lat, lon).bright_black())
                        }
                        _ => String::new(),
                    };
                    println!(
                        "  {} {}{}",
                        p.id.to_string().bright_black(),
                        p.name.bold(),
                        coords
                    );
                }
            }
        }

        PlaceCommands::Delete { id } => {
            let pid = app.resolve_place_id(&id)?;
            app.delete_place(&pid)?;
            println!("{} {}", "Deleted:".yellow().bold(), id.bright_black());
        }
    }
    Ok(())
}
