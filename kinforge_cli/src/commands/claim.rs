use anyhow::{bail, Result};
use clap::{Subcommand, ValueEnum};
use kinforge_app::Application;
use kinforge_core::models::*;

#[derive(Clone, ValueEnum)]
pub enum SourceClass {
    Unknown,
    Original,
    Derivative,
    Authored,
}
#[derive(Clone, ValueEnum)]
pub enum InfoClass {
    Unknown,
    Primary,
    Secondary,
}
#[derive(Clone, ValueEnum)]
pub enum EvidenceClass {
    Unknown,
    Direct,
    Indirect,
    Negative,
}
#[derive(Clone, ValueEnum)]
pub enum Assessment {
    Unresolved,
    Supported,
    Rejected,
}

#[derive(Subcommand)]
pub enum ClaimCommands {
    /// Record a source's assertion without changing established tree relationships.
    Add {
        #[arg(long)]
        person: String,
        #[arg(long)]
        source: String,
        #[arg(long)]
        field: String,
        #[arg(long)]
        value: String,
        #[arg(long)]
        locator: Option<String>,
        #[arg(long)]
        transcription: Option<String>,
        #[arg(long)]
        translation: Option<String>,
        #[arg(long)]
        translation_notes: Option<String>,
        #[arg(long, value_enum, default_value = "unknown")]
        source_kind: SourceClass,
        #[arg(long, value_enum, default_value = "unknown")]
        information_kind: InfoClass,
        #[arg(long, value_enum, default_value = "unknown")]
        evidence_kind: EvidenceClass,
    },
    /// List independent claims, optionally for a person.
    List {
        #[arg(long)]
        person: Option<String>,
    },
    /// Record an assessment with reasoning. Never promotes the claim into the tree.
    Assess {
        id: String,
        #[arg(long, value_enum)]
        status: Assessment,
        #[arg(long)]
        rationale: Option<String>,
    },
}

pub fn handle(cmd: ClaimCommands, app: &Application) -> Result<()> {
    match cmd {
        ClaimCommands::Add {
            person,
            source,
            field,
            value,
            locator,
            transcription,
            translation,
            translation_notes,
            source_kind,
            information_kind,
            evidence_kind,
        } => {
            let mut c = EvidenceClaim::new(
                app.resolve_person_id(&person)?,
                app.resolve_source_id(&source)?,
            );
            c.field = field;
            c.proposed_value = value;
            c.locator = locator;
            c.transcription = transcription;
            c.translation = translation;
            c.translation_notes = translation_notes;
            c.source_kind = match source_kind {
                SourceClass::Unknown => SourceKind::Unknown,
                SourceClass::Original => SourceKind::Original,
                SourceClass::Derivative => SourceKind::Derivative,
                SourceClass::Authored => SourceKind::Authored,
            };
            c.information_kind = match information_kind {
                InfoClass::Unknown => InformationKind::Unknown,
                InfoClass::Primary => InformationKind::Primary,
                InfoClass::Secondary => InformationKind::Secondary,
            };
            c.evidence_kind = match evidence_kind {
                EvidenceClass::Unknown => EvidenceKind::Unknown,
                EvidenceClass::Direct => EvidenceKind::Direct,
                EvidenceClass::Indirect => EvidenceKind::Indirect,
                EvidenceClass::Negative => EvidenceKind::Negative,
            };
            let c = app.create_claim(c)?;
            println!("Recorded independent claim {}", c.id);
        }
        ClaimCommands::List { person } => {
            let person = person.map(|v| app.resolve_person_id(&v)).transpose()?;
            for c in app
                .list_claims()?
                .into_iter()
                .filter(|c| person.as_ref().is_none_or(|p| p == &c.person_id))
            {
                println!(
                    "{} | {} | {}: {} | {}",
                    c.id, c.person_id, c.field, c.proposed_value, c.status
                );
                println!(
                    "  Source {} | {} | {} / {} / {}",
                    c.source_id,
                    c.locator.as_deref().unwrap_or("No locator"),
                    c.source_kind,
                    c.information_kind,
                    c.evidence_kind
                );
                if let Some(v) = c.transcription {
                    println!("  Transcription: {v}");
                }
                if let Some(v) = c.translation {
                    println!("  Translation: {v}");
                }
                if let Some(v) = c.translation_notes {
                    println!("  Translation provenance: {v}");
                }
                if let Some(v) = c.rationale {
                    println!("  Reasoning: {v}");
                }
            }
        }
        ClaimCommands::Assess {
            id,
            status,
            rationale,
        } => {
            let candidates: Vec<_> = app
                .list_claims()?
                .into_iter()
                .filter(|c| !id.is_empty() && c.id.as_str().starts_with(&id))
                .collect();
            if candidates.len() != 1 {
                bail!("Claim ID must identify exactly one existing claim");
            }
            let original = &candidates[0];
            let mut updated = original.clone();
            updated.status = match status {
                Assessment::Unresolved => ClaimStatus::Unresolved,
                Assessment::Supported => ClaimStatus::Supported,
                Assessment::Rejected => ClaimStatus::Rejected,
            };
            updated.rationale = rationale;
            app.update_claim_checked(original, updated)?;
            println!("Claim assessment saved; tree unchanged.");
        }
    }
    Ok(())
}
