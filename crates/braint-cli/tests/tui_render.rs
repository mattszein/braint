//! TUI snapshot tests using ratatui's TestBackend.

use braint_cli::tui::{App, layout};
use ratatui::{Terminal, backend::TestBackend};

#[test]
fn initial_render_is_stable() {
    let backend = TestBackend::new(80, 24);
    let mut terminal = Terminal::new(backend).unwrap();
    let mut app = App::new();
    terminal.draw(|f| layout::render(&mut app, f)).unwrap();
    let buffer = terminal.backend().buffer().clone();
    // Header contains brand name
    let first_line: String = (0..80)
        .map(|x| buffer[(x, 0)].symbol().to_string())
        .collect();
    assert!(
        first_line.contains("braint"),
        "header should contain 'braint'"
    );
    // Inspector layout: Today panel and Activity panel visible
    let rendered: String = buffer
        .content()
        .iter()
        .map(|c| c.symbol().to_string())
        .collect();
    assert!(rendered.contains("Tasks"), "should have Tasks panel");
    assert!(rendered.contains("Activity"), "should have Activity panel");
}

#[test]
fn after_entries_shows_in_scratch() {
    use braint_proto::{Entry, EntryId, EntryKind, Hlc};
    let backend = TestBackend::new(80, 24);
    let mut terminal = Terminal::new(backend).unwrap();
    let mut app = App::new();

    let hlc = Hlc::pack(1000, 0);
    for i in 0..3 {
        let entry = Entry {
            id: EntryId::generate(),
            kind: EntryKind::Idea,
            title: format!("test entry {i}"),
            body: String::new(),
            status: None,
            created_hlc: hlc,
            updated_hlc: hlc,
            deleted_at: None,
            tags: Vec::new(),
        };
        app.scratch.push(entry);
    }

    terminal.draw(|f| layout::render(&mut app, f)).unwrap();
    let buffer = terminal.backend().buffer().clone();
    let rendered: String = buffer
        .content()
        .iter()
        .map(|c| c.symbol().to_string())
        .collect();
    assert!(rendered.contains("test entry"), "should show entries");
    // Tab header shows total count in "all(3)" tab
    assert!(rendered.contains("all(3)"), "all-tab count should be 3");
}
