use super::*;
use std::collections::HashMap;
use std::fmt::Write as _;
use std::io::Write as _;
use std::path::Path;

pub(crate) fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

pub(crate) fn publish(path: &Path, title: &str, body: &str) -> kinforge_core::KinforgeResult<()> {
    if path
        .extension()
        .and_then(|s| s.to_str())
        .is_none_or(|s| !s.eq_ignore_ascii_case("html"))
    {
        return Err(kinforge_core::KinforgeError::Validation(
            "Choose a new .html file".into(),
        ));
    }
    let html = format!(
        r#"<!DOCTYPE html><html lang="en"><head><meta charset="UTF-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>{}</title><style>
    @page {{size: A4; margin: 16mm;}}
    * {{box-sizing:border-box;}} body {{font-family:system-ui,sans-serif;color:#182a3a;background:white;max-width:1100px;margin:24px auto;padding:0 22px;font-size:11pt;line-height:1.5;}}
    h1 {{font-family:Georgia,serif;font-size:28pt;color:#183d50;border-bottom:3px solid #277b85;padding-bottom:12px;}} h2 {{font-family:Georgia,serif;color:#183d50;font-size:19pt;}} h3 {{font-size:13pt;color:#27636d;margin-top:24px;}}
    p {{white-space:pre-wrap;overflow-wrap:anywhere;}} table {{border-collapse:collapse;width:100%;margin:12px 0;}} th,td {{text-align:left;padding:8px;vertical-align:top;border-bottom:1px solid #ccd5d9;white-space:pre-wrap;overflow-wrap:anywhere;}} th {{background:#e6eff1;}} tr {{break-inside:avoid;}}
    .muted {{color:#536672;font-size:9pt;}} .notice {{border-left:3px solid #c08b39;padding:8px 12px;background:#faf5e8;}} .person {{margin:20px 0 40px;}} svg {{max-width:100%;height:auto;}} pre {{white-space:pre-wrap;overflow-wrap:anywhere;}}
    @media print {{body {{max-width:none;margin:0;padding:0;}} h2,h3 {{break-after:avoid;}} .person + .person {{break-before:page;}} thead {{display:table-header-group;}} svg {{break-inside:avoid;}}}}
    </style></head><body><h1>{}</h1><p class="muted">Kinforge Family History · Local research export · Contains private genealogy information</p>{}</body></html>"#,
        escape(title),
        escape(title),
        body
    );
    kinforge_storage::backup::publish_new_file(path, |file| {
        file.write_all(html.as_bytes())?;
        Ok(())
    })
}

pub(crate) fn table(out: &mut String, head: &[&str], rows: &[Vec<String>]) {
    if rows.is_empty() {
        out.push_str("<p class=\"muted\">No records entered.</p>");
        return;
    }
    out.push_str("<table><thead><tr>");
    for h in head {
        let _ = write!(out, "<th>{}</th>", escape(h));
    }
    out.push_str("</tr></thead><tbody>");
    for row in rows {
        out.push_str("<tr>");
        for value in row {
            let _ = write!(out, "<td>{}</td>", escape(value));
        }
        out.push_str("</tr>");
    }
    out.push_str("</tbody></table>");
}

fn required_reference<'a, K: std::hash::Hash + Eq + std::fmt::Display>(
    records: &'a HashMap<K, String>,
    id: &K,
    kind: &str,
) -> kinforge_core::KinforgeResult<&'a str> {
    records.get(id).map(String::as_str).ok_or_else(|| {
        kinforge_core::KinforgeError::Validation(format!("Unresolved {kind} reference {id}"))
    })
}

pub(crate) fn family(
    app: &Application,
    selected: Option<&PersonId>,
    path: &Path,
) -> kinforge_core::KinforgeResult<()> {
    let db = app.database();
    let out = db.atomic(||{
        let all=db.list_people()?;
        let names:HashMap<_,_>=all.iter().map(|p|(p.id.clone(),p.display_name())).collect();
        let people:Vec<_>=all.iter().filter(|p|selected.is_none_or(|id|*id==p.id)).collect();
        if selected.is_some()&&people.is_empty(){return Err(kinforge_core::KinforgeError::Validation("Choose an existing person".into()));}
        let places:HashMap<_,_>=db.list_places()?.into_iter().map(|p|(p.id,p.name)).collect();
        let sources:HashMap<_,_>=db.list_sources()?.into_iter().map(|s|(s.id,s.title)).collect();
        let claims=db.list_claims()?;
        let mut out=String::new();
        let _=write!(out,"<p>{} individual(s). Dates and independent assertions are reproduced as recorded.</p><p class=\"notice\">Missing data is not evidence of absence. Competing assertions are not automatically established family facts.</p>",people.len());
        for p in people{
            let _=write!(out,"<section class=\"person\"><h2>{}</h2><p class=\"muted\">Record {} · {}</p>",escape(&p.display_name()),escape(&p.id.as_str()),escape(&p.sex.to_string()));
            if let Some(notes)=&p.notes{let _=write!(out,"<p>{}</p>",escape(notes));}
            out.push_str("<h3>Recorded names</h3>");
            let rows=p.names.iter().map(|n|vec![n.full_name(),n.name_type.to_string()]).collect::<Vec<_>>();
            table(&mut out,&["Name","Type"],&rows);
            out.push_str("<h3>Life timeline and citations</h3>");
            let mut events=db.list_events_for_person(&p.id)?;
            crate::event_order::sort_events(&mut events);
            let mut rows=Vec::new();
            for e in events{
                let mut citations=Vec::new();
                for c in db.list_citations_for_event(&e.id)?{
                    citations.push(format!("{} | {} | {} | {}",required_reference(&sources, &c.source_id, "source")?,c.page.as_deref().unwrap_or("No locator"),c.confidence,c.notes.as_deref().unwrap_or("")));
                }
                let others=std::iter::once(&e.person_id).chain(e.partner_id.iter()).chain(e.additional_parent_id.iter()).filter(|id|**id!=p.id).map(|id| required_reference(&names,id,"person")).collect::<kinforge_core::KinforgeResult<Vec<_>>>()?.join(", ");
                rows.push(vec![e.date.as_ref().map(ToString::to_string).unwrap_or_else(||"Undated".into()),format!("{} {}",e.event_type,others),e.place_id.as_ref().map(|id|required_reference(&places,id,"place")).transpose()?.unwrap_or_default().to_owned(),[e.description,e.notes].into_iter().flatten().collect::<Vec<_>>().join("\n"),citations.join("\n")]);
            }
            table(&mut out,&["Date","Event","Place","Details","Sources / locators"],&rows);
            out.push_str("<h3>Recorded family relationships</h3>");
            let rows=db.list_relationships_for_person(&p.id)?.into_iter().map(|r|{
                let other=if r.person1_id==p.id{&r.person2_id}else{&r.person1_id};
                Ok(vec![required_reference(&names,other,"person")?.to_owned(),family_tree::relation_label(&r,&p.id).into(),r.notes.unwrap_or_default()])
            }).collect::<kinforge_core::KinforgeResult<Vec<_>>>()?;
            table(&mut out,&["Individual","Relationship to this person","Notes"],&rows);
            out.push_str("<h3>Independent source assertions</h3>");
            let rows=claims.iter().filter(|c|c.person_id==p.id).map(|c|Ok(vec![c.field.clone(),c.proposed_value.clone(),required_reference(&sources,&c.source_id,"source")?.to_owned(),c.locator.clone().unwrap_or_default(),c.transcription.clone().unwrap_or_default(),c.translation.clone().unwrap_or_default(),c.translation_notes.clone().unwrap_or_default(),format!("{}\n{}",c.status,c.rationale.as_deref().unwrap_or(""))])).collect::<kinforge_core::KinforgeResult<Vec<_>>>()?;
            table(&mut out,&["Field","Assertion","Source","Locator","Original wording","Translation","Translation provenance","Assessment"],&rows);
            out.push_str("<h3>Research tasks</h3>");
            let rows=app.list_tasks_for_person(&p.id)?.iter().map(|t|vec![t.description.clone(),t.status.to_string(),t.notes.clone().unwrap_or_default()]).collect::<Vec<_>>();
            table(&mut out,&["Task","Status","Notes"],&rows);
            out.push_str("<h3>Linked documents and photographs</h3>");
            let rows=app.list_media_for_person(&p.id)?.iter().map(|m|vec![m.title.clone(),m.media_type.to_string(),m.description.clone().unwrap_or_default()]).collect::<Vec<_>>();
            table(&mut out,&["Title","Type","Description"],&rows);
            out.push_str("</section>");
        }
        Ok(out)
    })?;
    publish(
        path,
        if selected.is_some() {
            "Individual family history"
        } else {
            "Family history register"
        },
        &out,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn print_markup_escapes_record_text_and_never_overwrites() {
        let dir = std::env::temp_dir().join(format!("kf-print-{}", PersonId::new()));
        std::fs::create_dir(&dir).unwrap();
        struct Cleanup(PathBuf);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let _cleanup = Cleanup(dir.clone());
        let app = Application::open_in_memory().unwrap();
        app.add_person(
            Some("Élise"),
            Some("<script>"),
            Sex::Unknown,
            Some("Evidence & notes"),
        )
        .unwrap();
        let file = dir.join("register.html");
        family(&app, None, &file).unwrap();
        let content = std::fs::read_to_string(&file).unwrap();
        assert!(content.contains("Élise &lt;script&gt;"));
        assert!(!content.contains("<script>"));
        assert!(content.contains("Evidence &amp; notes"));
        assert!(family(&app, None, &file).is_err());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), content);
    }

    #[test]
    fn unresolved_place_refuses_print_publication() {
        let dir = std::env::temp_dir().join(format!("kf-print-ref-{}", PersonId::new()));
        std::fs::create_dir(&dir).unwrap();
        struct Cleanup(PathBuf);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let _cleanup = Cleanup(dir.clone());
        let path = dir.join("library.db");
        let db = kinforge_storage::Database::open(&path).unwrap();
        let person = kinforge_core::models::Person::new(Sex::Unknown);
        db.insert_person(&person).unwrap();
        let mut event = kinforge_core::models::Event::new(
            kinforge_core::models::EventType::Birth,
            person.id.clone(),
        );
        let place = kinforge_core::models::Place::new("Synthetic locality");
        db.insert_place(&place).unwrap();
        event.place_id = Some(place.id.clone());
        db.insert_event(&event).unwrap();
        drop(db);
        let app = Application::open_existing_read_only(kinforge_config::Config {
            database_path: path.clone(),
            backup_on_open: false,
            ..Default::default()
        })
        .unwrap();
        let sql = rusqlite::Connection::open(&path).unwrap();
        sql.execute_batch("PRAGMA foreign_keys=OFF").unwrap();
        sql.execute("DELETE FROM places WHERE id=?1", [place.id.as_str()])
            .unwrap();
        drop(sql);
        let dest = dir.join("report.html");
        let err = family(&app, None, &dest).unwrap_err();
        assert!(err.to_string().contains("Unresolved place reference"));
        assert!(!dest.exists());
        assert!(std::fs::read_dir(&dir).unwrap().all(|e| !e
            .unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with(".kf-export-")));
    }
}
