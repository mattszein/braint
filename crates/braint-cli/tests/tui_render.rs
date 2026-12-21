//! Phase 4 TUI snapshot and state-transition tests using `ratatui::backend::TestBackend`.

use braint_cli::config::TuiConfig;
use braint_cli::tui::app::overlay::{
    AssignState, BatchTagState, CaptureState, DetailState, LinkCandidate, LinkState, Overlay,
    ReviewLens, ReviewState, TriageState,
};
use braint_cli::tui::app::{MainTab, PaneFocus, SidebarFilter, WorkspaceView};
use braint_cli::tui::panels::tasks::DateFilter;
use braint_cli::tui::{App, apply_ws_event, layout};
use braint_proto::{
    ActivityRecord, DeviceId, DocumentRef, DocumentRefId, EntityId, Entry, EntryId, EntryKind, Hlc,
    TaskStatus, WsEvent,
};
use ratatui::{Terminal, backend::TestBackend};

fn render_to_string(app: &mut App, width: u16, height: u16) -> String {
    let backend = TestBackend::new(width, height);
    let mut terminal = Terminal::new(backend).unwrap();
    terminal.draw(|f| layout::render(app, f)).unwrap();
    let buffer = terminal.backend().buffer().clone();
    let mut out = String::new();
    for y in 0..height {
        for x in 0..width {
            out.push_str(buffer[(x, y)].symbol());
        }
        out.push('\n');
    }
    out
}

fn make_entry(kind: EntryKind, title: &str, tags: &[&str], status: Option<TaskStatus>) -> Entry {
    let hlc = Hlc::pack(10_000, 0);
    Entry {
        id: EntryId::generate(),
        kind,
        title: title.to_string(),
        body: String::new(),
        status,
        created_hlc: hlc,
        updated_hlc: hlc,
        deleted_at: None,
        tags: tags.iter().map(|s| s.to_string()).collect(),
    }
}

fn make_doc(provider: &str, uri: &str, title: &str) -> DocumentRef {
    DocumentRef {
        id: DocumentRefId::generate(),
        provider: provider.to_string(),
        uri: uri.to_string(),
        title: title.to_string(),
        mime_type: "text/markdown".to_string(),
        content_hash: Some("deadbeef".to_string()),
        summary: "Short doc summary".to_string(),
        updated_hlc: Hlc::pack(10_000, 0),
        deleted_at: None,
    }
}

#[test]
fn initial_render_is_stable_and_activity_is_hidden_by_default() {
    let mut app = App::new();
    let rendered = render_to_string(&mut app, 115, 30);

    assert!(
        rendered.contains("braint"),
        "header should contain 'braint'"
    );
    assert!(
        rendered.contains("Organize"),
        "should have Organize sidebar"
    );
    assert!(
        rendered.contains("Scope: [All]"),
        "sidebar should show Scope header"
    );
    assert!(rendered.contains("Scratch"), "sidebar should have Scratch");
    assert!(rendered.contains("Tasks(0)"), "should show Tasks tab");
    assert!(rendered.contains("Notes(0)"), "should show Notes tab");
    assert!(rendered.contains("Docs(0)"), "should show Docs tab");
    assert!(rendered.contains("Preview"), "should have Preview card");
    assert!(!app.show_activity);
    assert!(!rendered.contains("│ Activity "));

    app.toggle_activity();
    let with_act = render_to_string(&mut app, 115, 30);
    assert!(with_act.contains("Activity"));
}

#[test]
fn tasks_notes_docs_tabs_and_3axis_sidebar_render() {
    let mut app = App::new();
    app.tasks_date_filter = DateFilter::All;

    let scratch_idea = make_entry(EntryKind::Note, "untriaged spark", &["#idea"], None);
    let task_entry = make_entry(
        EntryKind::Task,
        "ship phase 4 tui",
        &[
            "scope:work",
            "project:braint",
            "category:apps",
            "when:today",
        ],
        Some(TaskStatus::Open),
    );
    let note_entry = make_entry(
        EntryKind::Note,
        "architecture decision record",
        &["scope:work", "project:braint", "category:apps"],
        None,
    );
    let doc_ref = make_doc("local_fs", "braint/spec.md", "spec.md");

    app.load_entries(vec![scratch_idea, task_entry, note_entry]);
    app.load_documents(vec![doc_ref]);

    // Sidebar displays discovered projects & categories
    app.set_main_tab(MainTab::Tasks);
    let r_tasks = render_to_string(&mut app, 125, 32);
    assert!(r_tasks.contains("Tasks(1)"));
    assert!(r_tasks.contains("ship phase 4 tui"));
    assert!(r_tasks.contains("Entry Info"));
    assert!(r_tasks.contains("Body & Links"));
    assert!(r_tasks.contains("apps"));

    // Tab 2: Notes shows both regular notes & #idea notes
    app.set_main_tab(MainTab::Notes);
    let r_notes = render_to_string(&mut app, 125, 32);
    assert!(r_notes.contains("Notes(2)"));
    assert!(r_notes.contains("untriaged spark"));
    assert!(r_notes.contains("architecture decision record"));

    // Tab 3: Docs renders distinct Document Info + Content cards
    app.set_main_tab(MainTab::Documents);
    app.preview.doc_content_lines = vec!["# Spec".into(), "Live markdown preview line.".into()];
    let r_docs = render_to_string(&mut app, 125, 32);
    assert!(r_docs.contains("Docs(1)"));
    assert!(r_docs.contains("local_fs"));
    assert!(r_docs.contains("Document Info"));
    assert!(r_docs.contains("Content · spec.md"));
    assert!(r_docs.contains("Live markdown preview line."));
}

#[test]
fn focus_lens_pins_always_items_across_projects() {
    let cfg = TuiConfig {
        effects: false,
        ..Default::default()
    };
    let mut app = App::with_config(&cfg, Some("braint".to_string()));
    app.tasks_date_filter = DateFilter::All;

    let t_braint = make_entry(
        EntryKind::Task,
        "refactor layout",
        &["scope:work", "project:braint"],
        Some(TaskStatus::Open),
    );
    let t_hidden = make_entry(
        EntryKind::Task,
        "paint fence",
        &["scope:personal", "project:home"],
        Some(TaskStatus::Open),
    );
    let t_always = make_entry(
        EntryKind::Task,
        "drink water",
        &["scope:personal", "category:health", "pin:always"],
        Some(TaskStatus::Open),
    );

    app.load_entries(vec![t_braint, t_hidden, t_always]);
    assert_eq!(app.sidebar_filter, SidebarFilter::Project("braint".into()));

    let rendered = render_to_string(&mut app, 125, 32);
    assert!(rendered.contains("focus:braint"));
    assert!(rendered.contains("drink water"));
    assert!(rendered.contains("refactor layout"));
    assert!(!rendered.contains("paint fence"));
}

#[test]
fn view_cache_does_not_rebuild_on_clean_frames() {
    let mut app = App::new();
    let e = make_entry(EntryKind::Note, "cached item", &["#idea"], None);
    app.load_entries(vec![e]);
    let rebuilds_after_load = app.cache.rebuild_count;

    let _ = render_to_string(&mut app, 100, 28);
    let _ = render_to_string(&mut app, 100, 28);
    let _ = render_to_string(&mut app, 100, 28);
    assert_eq!(
        app.cache.rebuild_count, rebuilds_after_load,
        "rendering clean frames must not trigger ViewCache rebuilds"
    );
}

#[test]
fn overlays_render_exclusively() {
    let cfg = TuiConfig {
        effects: false,
        ..Default::default()
    };
    let mut app = App::with_config(&cfg, None);
    let e = make_entry(
        EntryKind::Task,
        "sample entry",
        &[
            "scope:work",
            "project:braint",
            "category:apps",
            "when:today",
        ],
        Some(TaskStatus::Open),
    );
    let e_id = e.id;
    app.load_entries(vec![e.clone()]);

    app.active_overlay = Some(Overlay::Help);
    assert!(render_to_string(&mut app, 115, 34).contains("Quick Capture"));

    app.active_overlay = Some(Overlay::QuickCapture(CaptureState::new(
        EntryKind::Task,
        Some("work"),
        Some("braint"),
        Some("apps"),
        "today",
    )));
    assert!(render_to_string(&mut app, 115, 34).contains("Categories:"));

    app.active_overlay = Some(Overlay::ScratchTriage(TriageState::new(vec![e_id])));
    assert!(render_to_string(&mut app, 115, 34).contains("Scratch Triage (1/1)"));

    app.active_overlay = Some(Overlay::Detail(DetailState::new(e.clone(), Vec::new())));
    assert!(render_to_string(&mut app, 115, 34).contains("Entry Detail"));

    app.active_overlay = Some(Overlay::Link(LinkState {
        from_id: EntityId::from(e_id),
        from_title: e.title.clone(),
        query: String::new(),
        target_cursor: 0,
        type_cursor: 0,
        targets: vec![LinkCandidate {
            id: EntityId::from(DocumentRefId::generate()),
            badge: "doc:local_fs".into(),
            title: "spec.md".into(),
        }],
    }));
    assert!(render_to_string(&mut app, 115, 34).contains("relates_to"));

    app.active_overlay = Some(Overlay::Review(ReviewState {
        lens: ReviewLens::Week,
        entries: vec![e.clone()],
    }));
    assert!(render_to_string(&mut app, 115, 34).contains("Review Done Tasks"));

    app.active_overlay = Some(Overlay::BatchTag(BatchTagState {
        entry_ids: vec![e_id],
        input: "+urgent".into(),
    }));
    assert!(render_to_string(&mut app, 115, 34).contains("Batch Tag"));

    app.active_overlay = Some(Overlay::BatchDelete(vec![e_id]));
    assert!(render_to_string(&mut app, 115, 34).contains("Confirm Delete"));

    app.active_overlay = Some(Overlay::WeekAssign(AssignState {
        entry_id: e_id,
        entry_title: e.title,
        day_cursor: 0,
    }));
    app.view = WorkspaceView::WeekPlanner;
    app.pane_focus = PaneFocus::Pool;
    assert!(render_to_string(&mut app, 115, 34).contains("Assign Task to Day"));
}

#[test]
fn ws_doc_events_update_documents_tab_cache() {
    let mut app = App::new();
    app.set_main_tab(MainTab::Documents);

    let doc = make_doc("s3", "braint/report.pdf", "report.pdf");
    let doc_id = doc.id;
    apply_ws_event(&mut app, WsEvent::DocRefUpserted { doc });
    app.ensure_cache();
    assert_eq!(app.cache.doc_indices.len(), 1);
    assert!(render_to_string(&mut app, 115, 30).contains("report.pdf"));

    apply_ws_event(
        &mut app,
        WsEvent::DocRefDeleted {
            id: doc_id,
            deleted_at: Hlc::pack(20_000, 0),
        },
    );
    app.ensure_cache();
    assert!(app.cache.doc_indices.is_empty());
}

#[test]
fn topbar_renders_live_sync_status_indicator() {
    let mut app = App::new();

    apply_ws_event(
        &mut app,
        WsEvent::SyncStatus {
            connected_peers: 1,
            total_peers: 2,
            syncing: false,
            last_sync_ms: Some(1_700_000_000_000),
        },
    );
    let rendered = render_to_string(&mut app, 115, 30);
    assert!(rendered.contains("⇄ 1/2"));

    apply_ws_event(
        &mut app,
        WsEvent::SyncStatus {
            connected_peers: 1,
            total_peers: 2,
            syncing: true,
            last_sync_ms: Some(1_700_000_000_000),
        },
    );
    let rendered_syncing = render_to_string(&mut app, 115, 30);
    assert!(rendered_syncing.contains("⟳ sync"));
}

#[test]
fn activity_replace_records_deduplicates_and_offline_indicator_renders() {
    let mut app = App::new();

    let rec = ActivityRecord {
        seq: 1,
        ts_ms: 1_700_000_000_000,
        device_id: DeviceId::generate(),
        actor: "cli".into(),
        change_type: "entry_created".into(),
        entity_id: EntityId::from(EntryId::generate()),
        summary: "Created task".into(),
    };

    app.activity.replace_records(std::slice::from_ref(&rec));
    assert_eq!(app.activity.lines.len(), 1);
    app.activity.replace_records(&[rec.clone(), rec]);
    assert_eq!(app.activity.lines.len(), 2);
    app.activity.scroll = 1;
    app.activity.replace_records(&[]);
    assert!(app.activity.lines.is_empty());
    assert_eq!(app.activity.scroll, 0);

    // Offline indicator without sync peers (renders throbber without panicking).
    app.daemon_ok = false;
    app.sync_status.total_peers = 0;
    let offline_no_sync = render_to_string(&mut app, 115, 30);
    assert!(offline_no_sync.contains("braint"));
    assert!(!offline_no_sync.contains("●"));

    // Offline indicator with sync peers (renders hollow circle `○` beside sync pill).
    app.sync_status.total_peers = 2;
    app.sync_status.connected_peers = 0;
    let offline_with_sync = render_to_string(&mut app, 115, 30);
    assert!(offline_with_sync.contains("⇄ 0/2"));
    assert!(offline_with_sync.contains("○"));
}
