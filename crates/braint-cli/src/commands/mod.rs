//! Simplified v0.2 CLI command dispatch over `braint-api`.

use crate::args::{Cli, Command, DocSubcommand, SyncSubcommand};
use crate::config::{CliConfig, read_focus, write_focus};
use crate::editor::edit_in_editor;
use crate::error::{CliError, Result};
use crate::output::{OutputMode, print_entry_detail, print_entry_line, print_json, short_id};
use base64::Engine as _;
use braint_api::BraintClient;
use braint_core::normalize_tag;
use braint_proto::{
    CreateEntryRequest, CreateLinkRequest, EntityId, EntryKind, IngestOutcome, IngestTextRequest,
    LinkDirection, ListDocumentsQuery, SaveDocumentRequest, SearchQuery, TagPatchRequest,
    TaskStatus, UpdateEntryRequest,
};
use clap::CommandFactory;
use is_terminal::IsTerminal;
use std::io::Read;
use std::path::Path;

pub async fn dispatch(cli: &Cli) -> Result<()> {
    let mode = OutputMode::from_flag(cli.json);
    let cfg = CliConfig::resolve(cli.url.as_deref(), cli.token.as_deref());
    let mut client = BraintClient::new(cfg.url).with_actor("cli");
    if let Some(tok) = cfg.auth_token {
        client = client.with_token(tok);
    }

    match &cli.cmd {
        Some(Command::Idea { text }) => {
            let body = format!("idea {}", text.join(" "));
            run_ingest(&client, body, read_focus(), &mode).await
        }
        Some(Command::Task { text }) => {
            let body = format!("task {}", text.join(" "));
            run_ingest(&client, body, read_focus(), &mode).await
        }
        Some(Command::Note { text }) => {
            if !text.is_empty() {
                let body = format!("note {}", text.join(" "));
                run_ingest(&client, body, read_focus(), &mode).await
            } else if std::io::stdin().is_terminal() {
                let Some((title, body)) = edit_in_editor("")? else {
                    println!("aborted: empty note");
                    return Ok(());
                };
                let mut tags = Vec::new();
                if let Some(proj) = read_focus()
                    && let Some(norm) = normalize_tag(&format!("project:{proj}"))
                {
                    tags.push(norm);
                }
                let entry = client
                    .create_entry(&CreateEntryRequest {
                        kind: EntryKind::Note,
                        title,
                        body,
                        status: None,
                        tags,
                    })
                    .await?;
                print_entry_line(&entry, &mode);
                Ok(())
            } else {
                let mut raw = String::new();
                std::io::stdin().read_to_string(&mut raw)?;
                let trimmed = raw.trim();
                if trimmed.is_empty() {
                    return Err(CliError::InvalidInput("empty note input".into()));
                }
                run_ingest(&client, format!("note -- {trimmed}"), read_focus(), &mode).await
            }
        }
        Some(Command::Done { id }) => {
            let entry = client
                .update_entry(
                    id,
                    &UpdateEntryRequest {
                        status: Some(Some(TaskStatus::Done)),
                        ..Default::default()
                    },
                )
                .await?;
            print_entry_line(&entry, &mode);
            Ok(())
        }
        Some(Command::Cancel { id }) => {
            let entry = client
                .update_entry(
                    id,
                    &UpdateEntryRequest {
                        status: Some(Some(TaskStatus::Cancelled)),
                        ..Default::default()
                    },
                )
                .await?;
            print_entry_line(&entry, &mode);
            Ok(())
        }
        Some(Command::Status { id, state }) => {
            let parsed_status: TaskStatus = state
                .parse()
                .map_err(|e: braint_proto::ParseEnumError| CliError::InvalidInput(e.to_string()))?;
            let entry = client
                .update_entry(
                    id,
                    &UpdateEntryRequest {
                        status: Some(Some(parsed_status)),
                        ..Default::default()
                    },
                )
                .await?;
            print_entry_line(&entry, &mode);
            Ok(())
        }
        Some(Command::Edit { id, kind, text }) => {
            let parsed_kind = match kind {
                Some(k) => Some(k.parse::<EntryKind>().map_err(
                    |e: braint_proto::ParseEnumError| CliError::InvalidInput(e.to_string()),
                )?),
                None => None,
            };

            if text.is_empty() && parsed_kind.is_none() {
                if !std::io::stdin().is_terminal() {
                    return Err(CliError::InvalidInput(
                        "no text provided and stdin is not a TTY for $EDITOR".into(),
                    ));
                }
                let existing = client.get_entry(id).await?;
                let initial = if existing.body.is_empty() {
                    existing.title.clone()
                } else {
                    format!("{}\n\n{}", existing.title, existing.body)
                };
                let Some((new_title, new_body)) = edit_in_editor(&initial)? else {
                    println!("aborted: empty buffer");
                    return Ok(());
                };
                let updated = client
                    .update_entry(
                        id,
                        &UpdateEntryRequest {
                            kind: parsed_kind,
                            title: Some(new_title),
                            body: Some(new_body),
                            status: None,
                        },
                    )
                    .await?;
                print_entry_line(&updated, &mode);
                Ok(())
            } else {
                let raw = text.join(" ");
                let (new_title, new_body) = if raw.trim().is_empty() {
                    (None, None)
                } else {
                    match raw.trim().split_once('\n') {
                        Some((t, b)) => (Some(t.trim().to_string()), Some(b.trim().to_string())),
                        None => (Some(raw.trim().to_string()), None),
                    }
                };
                let updated = client
                    .update_entry(
                        id,
                        &UpdateEntryRequest {
                            kind: parsed_kind,
                            title: new_title,
                            body: new_body,
                            status: None,
                        },
                    )
                    .await?;
                print_entry_line(&updated, &mode);
                Ok(())
            }
        }
        Some(Command::Tag { id, tags }) => {
            let mut add = Vec::new();
            let mut remove = Vec::new();
            let mut status_update: Option<TaskStatus> = None;

            for raw in tags {
                if let Some(inner) = raw.strip_prefix('-') {
                    if let Some(norm) = normalize_tag(inner) {
                        remove.push(norm);
                    }
                } else {
                    let stripped = raw.strip_prefix('+').unwrap_or(raw);
                    if let Some(st) = stripped.to_ascii_lowercase().strip_prefix("status:") {
                        let parsed: TaskStatus =
                            st.parse().map_err(|e: braint_proto::ParseEnumError| {
                                CliError::InvalidInput(e.to_string())
                            })?;
                        status_update = Some(parsed);
                    } else if let Some(norm) = normalize_tag(stripped) {
                        add.push(norm);
                    }
                }
            }

            if status_update.is_none() && add.is_empty() && remove.is_empty() {
                return Err(CliError::InvalidInput("no valid tags supplied".into()));
            }

            let mut updated = if let Some(st) = status_update {
                Some(
                    client
                        .update_entry(
                            id,
                            &UpdateEntryRequest {
                                status: Some(Some(st)),
                                ..Default::default()
                            },
                        )
                        .await?,
                )
            } else {
                None
            };

            if !add.is_empty() || !remove.is_empty() {
                updated = Some(
                    client
                        .patch_tags(id, &TagPatchRequest { add, remove })
                        .await?,
                );
            }

            if let Some(entry) = updated {
                print_entry_line(&entry, &mode);
            }
            Ok(())
        }
        Some(Command::Rm { id }) => {
            let resp = client.delete_entry(id).await?;
            match mode {
                OutputMode::Ndjson => print_json(&resp),
                OutputMode::Human => println!("deleted {}", short_id(resp.id)),
            }
            Ok(())
        }
        Some(Command::Link {
            from,
            to,
            direction,
        }) => {
            let dir: LinkDirection = direction
                .parse()
                .map_err(|e: braint_proto::ParseEnumError| CliError::InvalidInput(e.to_string()))?;
            let from_entry = client.get_entry(from).await?;
            let to_entry = client.get_entry(to).await?;
            let link = client
                .add_link(&CreateLinkRequest {
                    from: EntityId::from(from_entry.id),
                    to: EntityId::from(to_entry.id),
                    direction: dir,
                })
                .await?;
            match mode {
                OutputMode::Ndjson => print_json(&link),
                OutputMode::Human => println!(
                    "{} --[{}]--> {}",
                    short_id(link.from),
                    link.link_type.as_str(),
                    short_id(link.to)
                ),
            }
            Ok(())
        }
        Some(Command::Unlink {
            from,
            to,
            direction,
        }) => {
            let dir: LinkDirection = direction
                .parse()
                .map_err(|e: braint_proto::ParseEnumError| CliError::InvalidInput(e.to_string()))?;
            let from_entry = client.get_entry(from).await?;
            let to_entry = client.get_entry(to).await?;
            let resp = client
                .remove_link(&CreateLinkRequest {
                    from: EntityId::from(from_entry.id),
                    to: EntityId::from(to_entry.id),
                    direction: dir,
                })
                .await?;
            match mode {
                OutputMode::Ndjson => print_json(&resp),
                OutputMode::Human => {
                    if resp.removed {
                        println!(
                            "unlinked {} -> {}",
                            short_id(from_entry.id),
                            short_id(to_entry.id)
                        );
                    } else {
                        println!("no matching link found");
                    }
                }
            }
            Ok(())
        }
        Some(Command::Ls {
            kind,
            scope,
            project,
            categories,
            status,
            tags,
            today,
            scratch,
            all,
            limit,
        }) => {
            let parsed_kind = match kind {
                Some(k) => Some(k.parse::<EntryKind>().map_err(
                    |e: braint_proto::ParseEnumError| CliError::InvalidInput(e.to_string()),
                )?),
                None => None,
            };
            let parsed_status = match status {
                Some(s) => Some(s.parse::<TaskStatus>().map_err(
                    |e: braint_proto::ParseEnumError| CliError::InvalidInput(e.to_string()),
                )?),
                None => None,
            };
            let effective_project = if *all || *scratch {
                None
            } else {
                project.clone().or_else(read_focus)
            };
            let mut effective_tags = tags.clone();
            if let Some(sc) = scope
                && let Some(norm) = normalize_tag(&format!("scope:{sc}"))
            {
                effective_tags.push(norm);
            }
            for cat in categories {
                if let Some(norm) = normalize_tag(&format!("category:{cat}")) {
                    effective_tags.push(norm);
                }
            }
            let entries = client
                .list_entries(&SearchQuery {
                    q: None,
                    kind: parsed_kind,
                    project: effective_project,
                    status: parsed_status,
                    tags: effective_tags,
                    untriaged: *scratch,
                    when: (*today).then(|| "today".to_string()),
                    since_hlc: None,
                    limit: *limit,
                })
                .await?;
            if matches!(mode, OutputMode::Human) && entries.is_empty() {
                println!("no matching entries");
            } else {
                for entry in &entries {
                    print_entry_line(entry, &mode);
                }
            }
            Ok(())
        }
        Some(Command::Find {
            query,
            kind,
            project,
            limit,
        }) => {
            let parsed_kind = match kind {
                Some(k) => Some(k.parse::<EntryKind>().map_err(
                    |e: braint_proto::ParseEnumError| CliError::InvalidInput(e.to_string()),
                )?),
                None => None,
            };
            let resp = client
                .search(&SearchQuery {
                    q: Some(query.join(" ")),
                    kind: parsed_kind,
                    project: project.clone(),
                    limit: *limit,
                    ..Default::default()
                })
                .await?;
            if matches!(mode, OutputMode::Human)
                && resp.entries.is_empty()
                && resp.documents.is_empty()
            {
                println!("no results");
            } else {
                for entry in &resp.entries {
                    print_entry_line(entry, &mode);
                }
                for doc in &resp.documents {
                    match mode {
                        OutputMode::Ndjson => print_json(doc),
                        OutputMode::Human => {
                            println!("{}  doc  {} ({})", short_id(doc.id), doc.title, doc.uri)
                        }
                    }
                }
            }
            Ok(())
        }
        Some(Command::Show { id }) => {
            let entry = client.get_entry(id).await?;
            let links = client.list_links(&entry.id.to_string()).await?;
            print_entry_detail(&entry, &links, &mode);
            Ok(())
        }
        Some(Command::Focus { project, clear }) => {
            if *clear {
                write_focus(None)?;
                match mode {
                    OutputMode::Ndjson => print_json(&serde_json::json!({ "focus": null })),
                    OutputMode::Human => println!("focus cleared"),
                }
            } else if let Some(raw_proj) = project {
                let norm = normalize_tag(&format!("project:{raw_proj}"))
                    .and_then(|t| t.strip_prefix("project:").map(str::to_string))
                    .ok_or_else(|| CliError::InvalidInput("invalid project name".into()))?;
                write_focus(Some(&norm))?;
                match mode {
                    OutputMode::Ndjson => print_json(&serde_json::json!({ "focus": norm })),
                    OutputMode::Human => println!("focus: {norm}"),
                }
            } else {
                let current = read_focus();
                match mode {
                    OutputMode::Ndjson => print_json(&serde_json::json!({ "focus": current })),
                    OutputMode::Human => match current {
                        Some(p) => println!("focus: {p}"),
                        None => println!("no active focus (use `braint focus <project>`)"),
                    },
                }
            }
            Ok(())
        }
        Some(Command::Doc { sub }) => match sub {
            DocSubcommand::Save {
                target,
                project,
                uri,
                title,
                provider,
                link,
            } => {
                let mut target_proj: Option<String> = None;
                let mut file_path: Option<String> = None;
                for tok in target {
                    if let Some(p) = tok.strip_prefix("project:") {
                        if !p.trim().is_empty() {
                            target_proj = Some(p.trim().to_string());
                        }
                    } else if file_path.is_none() {
                        file_path = Some(tok.clone());
                    } else {
                        return Err(CliError::InvalidInput(format!(
                            "unexpected extra argument '{tok}' in `braint doc save`"
                        )));
                    }
                }
                let path_str = file_path.ok_or_else(|| {
                    CliError::InvalidInput("`braint doc save` requires a file path".into())
                })?;
                let bytes = std::fs::read(&path_str)?;
                let content_base64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
                let resolved_uri = match uri {
                    Some(u) => u.clone(),
                    None => Path::new(&path_str)
                        .file_name()
                        .and_then(|n| n.to_str())
                        .map(str::to_string)
                        .ok_or_else(|| {
                            CliError::InvalidInput("cannot infer filename from path".into())
                        })?,
                };
                let effective_project = project.clone().or(target_proj).or_else(read_focus);
                let link_entry_id = match link {
                    Some(id_or_prefix) => Some(client.get_entry(id_or_prefix).await?.id),
                    None => None,
                };
                let doc = client
                    .save_document(&SaveDocumentRequest {
                        uri: resolved_uri,
                        title: title.clone(),
                        mime_type: None,
                        provider: provider.clone(),
                        project: effective_project,
                        content_base64,
                        summary: None,
                        link_entry_id,
                    })
                    .await?;
                match mode {
                    OutputMode::Ndjson => print_json(&doc),
                    OutputMode::Human => println!(
                        "{}  {}  {}  ({})",
                        short_id(doc.id),
                        doc.provider,
                        doc.uri,
                        doc.title
                    ),
                }
                Ok(())
            }
            DocSubcommand::Get { id, out, meta } => {
                if *meta {
                    let doc = client.get_document(id).await?;
                    match mode {
                        OutputMode::Ndjson => print_json(&doc),
                        OutputMode::Human => {
                            println!("id:       {}", doc.id);
                            println!("provider: {}", doc.provider);
                            println!("uri:      {}", doc.uri);
                            println!("mime:     {}", doc.mime_type);
                            println!("title:    {}", doc.title);
                            if !doc.summary.is_empty() {
                                println!("summary:  {}", doc.summary);
                            }
                        }
                    }
                    return Ok(());
                }
                let resp = client.get_document_content(id).await?;
                let bytes = base64::engine::general_purpose::STANDARD
                    .decode(resp.content_base64.trim())
                    .map_err(|e| CliError::Daemon(format!("invalid base64 payload: {e}")))?;
                if let Some(out_path) = out {
                    std::fs::write(out_path, &bytes)?;
                    match mode {
                        OutputMode::Ndjson => print_json(&resp.doc),
                        OutputMode::Human => {
                            println!("wrote {} bytes to {}", bytes.len(), out_path.display())
                        }
                    }
                } else {
                    match mode {
                        OutputMode::Ndjson => print_json(&resp),
                        OutputMode::Human => {
                            let text = String::from_utf8_lossy(&bytes);
                            print!("{text}");
                        }
                    }
                }
                Ok(())
            }
            DocSubcommand::Ls {
                provider,
                project,
                q,
            } => {
                let docs = client
                    .list_documents(&ListDocumentsQuery {
                        provider: provider.clone(),
                        project: project.clone(),
                        q: q.clone(),
                    })
                    .await?;
                if matches!(mode, OutputMode::Human) && docs.is_empty() {
                    println!("no matching documents");
                } else {
                    for doc in &docs {
                        match mode {
                            OutputMode::Ndjson => print_json(doc),
                            OutputMode::Human => println!(
                                "{}  [{}]  {}  — {}",
                                short_id(doc.id),
                                doc.provider,
                                doc.uri,
                                doc.title
                            ),
                        }
                    }
                }
                Ok(())
            }
            DocSubcommand::Link {
                doc_id,
                entry_id,
                direction,
            } => {
                let dir: LinkDirection =
                    direction
                        .parse()
                        .map_err(|e: braint_proto::ParseEnumError| {
                            CliError::InvalidInput(e.to_string())
                        })?;
                let doc = client.get_document(doc_id).await?;
                let entry = client.get_entry(entry_id).await?;
                let link = client
                    .add_link(&CreateLinkRequest {
                        from: EntityId::from(doc.id),
                        to: EntityId::from(entry.id),
                        direction: dir,
                    })
                    .await?;
                match mode {
                    OutputMode::Ndjson => print_json(&link),
                    OutputMode::Human => println!(
                        "{} --[{}]--> {}",
                        short_id(link.from),
                        link.link_type.as_str(),
                        short_id(link.to)
                    ),
                }
                Ok(())
            }
            DocSubcommand::Rm { id } => {
                let resp = client.delete_document(id).await?;
                match mode {
                    OutputMode::Ndjson => print_json(&resp),
                    OutputMode::Human => println!("deleted doc {}", short_id(resp.id)),
                }
                Ok(())
            }
        },
        Some(Command::Sync { sub }) => match sub {
            SyncSubcommand::Status => {
                let status = client.sync_status().await?;
                match mode {
                    OutputMode::Ndjson => print_json(&status),
                    OutputMode::Human => {
                        let active_note = if status.syncing { " (syncing)" } else { "" };
                        println!(
                            "device {} | peers {}/{} online{}",
                            status.device_id,
                            status.connected_peers,
                            status.total_peers,
                            active_note
                        );
                        if status.peers.is_empty() {
                            println!("  (no peers configured)");
                        } else {
                            for peer in &status.peers {
                                let state_str = match peer.state {
                                    braint_proto::PeerConnectionState::Online => "online",
                                    braint_proto::PeerConnectionState::Syncing => "syncing",
                                    braint_proto::PeerConnectionState::Offline => "offline",
                                };
                                let err_note = peer
                                    .last_error
                                    .as_deref()
                                    .map(|e| format!(" — {e}"))
                                    .unwrap_or_default();
                                println!(
                                    "  {} [{}] {} (priority {}){}",
                                    peer.name, state_str, peer.url, peer.priority, err_note
                                );
                            }
                        }
                    }
                }
                Ok(())
            }
            SyncSubcommand::Now => {
                let res = client.sync_now().await?;
                match mode {
                    OutputMode::Ndjson => print_json(&res),
                    OutputMode::Human => {
                        println!(
                            "sync finished: pushed {} op(s), pulled {} op(s)",
                            res.total_pushed, res.total_pulled
                        );
                        for r in &res.results {
                            if r.ok {
                                println!(
                                    "  {} ({}): pushed {}, pulled {}",
                                    r.name, r.url, r.pushed, r.pulled
                                );
                            } else {
                                println!(
                                    "  {} ({}): failed — {}",
                                    r.name,
                                    r.url,
                                    r.error.as_deref().unwrap_or("unknown error")
                                );
                            }
                        }
                    }
                }
                Ok(())
            }
        },
        Some(Command::Completions { shell }) => {
            let mut cmd = Cli::command();
            clap_complete::generate(*shell, &mut cmd, "braint", &mut std::io::stdout());
            Ok(())
        }
        None => {
            if std::io::stdin().is_terminal() {
                let tui_cfg = CliConfig::load_tui_config();
                crate::tui::run(client.with_actor("tui"), tui_cfg).await
            } else {
                let mut raw = String::new();
                std::io::stdin().read_to_string(&mut raw)?;
                let trimmed = raw.trim();
                if trimmed.is_empty() {
                    return Err(CliError::InvalidInput("empty stdin input".into()));
                }
                run_ingest(&client, format!("idea -- {trimmed}"), read_focus(), &mode).await
            }
        }
    }
}

async fn run_ingest(
    client: &BraintClient,
    text: String,
    focus_project: Option<String>,
    mode: &OutputMode,
) -> Result<()> {
    let outcome = client
        .ingest(&IngestTextRequest {
            text,
            focus_project,
        })
        .await?;
    match outcome {
        IngestOutcome::Entry { entry } => print_entry_line(&entry, mode),
        IngestOutcome::Deleted { id, .. } => match mode {
            OutputMode::Ndjson => print_json(&serde_json::json!({ "deleted": id })),
            OutputMode::Human => println!("deleted {}", short_id(id)),
        },
        IngestOutcome::Linked { link } => match mode {
            OutputMode::Ndjson => print_json(&link),
            OutputMode::Human => println!(
                "{} --[{}]--> {}",
                short_id(link.from),
                link.link_type.as_str(),
                short_id(link.to)
            ),
        },
        IngestOutcome::Unlinked { from, to, removed } => match mode {
            OutputMode::Ndjson => {
                print_json(&serde_json::json!({ "from": from, "to": to, "removed": removed }))
            }
            OutputMode::Human => println!(
                "unlinked {} -> {} ({removed})",
                short_id(from),
                short_id(to)
            ),
        },
        IngestOutcome::Noop => {}
    }
    Ok(())
}
