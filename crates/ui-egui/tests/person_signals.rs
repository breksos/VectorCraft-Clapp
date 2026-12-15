//! What an agent host hears from the window: the person's doings only, while an agent's edits land in the window's own
//! undo history.
// Integration tests: unwrapping and panicking on failure is fine here, unlike in shipped code (AGENTS.md › Robustness).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::sync::mpsc;
use std::time::Duration;

use craft::automation::ControlRequest;
use craft::ui::runtime::frame::take_output;
use craft::ui::shell::embed;
use serde_json::{Value, json};
use vectorcraft_engine::Session;
use vectorcraft_ui_egui::person::{EDITED, VIEW};
use vectorcraft_ui_egui::{Services, VectorcraftApp};

/// Runs passes until what changed has settled and been told.
fn settle(app: &mut VectorcraftApp, ctx: &egui::Context) {
    for pass in 0..4 {
        app.adopt_context(ctx);
        embed::before_input(ctx, |out| app.frame_input(out));
        let mut out = ctx.run_ui(
            egui::RawInput {
                time: Some(f64::from(pass) * 0.35),
                focused: true,
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0))),
                ..Default::default()
            },
            |ui| app.tick(ui.ctx()),
        );
        let _ = app.frame_input(take_output(ctx));
        out.textures_delta.clear();
        std::thread::sleep(Duration::from_millis(350));
    }
}

#[test]
fn only_the_persons_doings_are_told_and_an_agents_edit_can_be_undone() {
    let mut session = Session::new();
    session.execute("file.new", &json!({"name": "drawing", "width": 400, "height": 300})).unwrap();
    let (requests, rx) = mpsc::channel();
    let mut app = VectorcraftApp::new(session, Services::default()).with_control(rx);
    let (told, heard) = mpsc::channel::<(&'static str, Value)>();
    app.listen_to_person(Box::new(move |name, report| told.send((name, report)).unwrap()));
    let ctx = egui::Context::default();
    embed::install(&ctx, craft::ui::testing::install_spec(), &vectorcraft_ui_egui::ui_fonts()).unwrap();
    let square = json!({"x": 10, "y": 10, "width": 50, "height": 50});

    // The agent draws: it lands in the window's document and nobody is told.
    let (request, answer) = ControlRequest::new("engine.execute", json!({"command": "shape.rectangle", "params": square}));
    requests.send(request).unwrap();
    settle(&mut app, &ctx);
    let reply = answer.try_recv().unwrap();
    assert_eq!(reply["ok"], true, "{reply}");
    assert_eq!(heard.try_iter().count(), 0, "the agent's own edit is no news to it");

    // The person takes it back: it is in their undo history, and this is told.
    app.run("edit.undo", json!({})).unwrap();
    settle(&mut app, &ctx);
    let reports: Vec<_> = heard.try_iter().collect();
    let edited = &reports.iter().find(|(name, _)| *name == EDITED).expect("the undo is told").1;
    assert!(edited["changes"][0].as_str().unwrap().starts_with("Undid: "), "{edited}");

    // The person draws and selects: both the change and the selection are told.
    app.run("shape.rectangle", square).unwrap();
    settle(&mut app, &ctx);
    let reports: Vec<_> = heard.try_iter().collect();
    assert!(reports.iter().any(|(name, _)| *name == EDITED), "{reports:?}");
    let view = &reports.iter().rfind(|(name, _)| *name == VIEW).expect("the new selection is told").1;
    assert_eq!(view["selectedCount"], 1, "{view}");
}
