use danger_ui::app::{App, Out, Page, Status};
use danger_ui::config::Config;
use danger_ui::core::{Input, UiState};
use danger_ui::gfx::{Canvas, Fonts};
use danger_ui::widgets_cfg::WidgetsDoc;

fn setup() -> (App, Canvas, UiState) {
    let d = concat!(env!("CARGO_MANIFEST_DIR"), "/preview/fonts/");
    let f = Fonts::new(&std::fs::read(format!("{d}Inter-Regular.ttf")).unwrap(), &std::fs::read(format!("{d}Inter-SemiBold.ttf")).unwrap()).unwrap();
    let cv = Canvas::new(960, 650, 1.0, f).unwrap();
    let app = App::new(Config::default(), WidgetsDoc::default(), Status { widgets_found: true, ..Default::default() });
    { let mut st = UiState::default(); st.dt = 0.016; (app, cv, st) }
}

// Simulates the Windows host: event pass (draw=false) then a paint pass (draw=true).
fn ev(app: &mut App, cv: &mut Canvas, st: &mut UiState, inp: &mut Input) {
    danger_ui::run_frame(app, cv, inp, st, false);
    inp.end_frame();
    danger_ui::run_frame(app, cv, inp, st, true);
}

fn click(app: &mut App, cv: &mut Canvas, st: &mut UiState, x: f32, y: f32) {
    let mut i = Input { mx: x, my: y, inside: true, ..Default::default() };
    ev(app, cv, st, &mut i);
    i.down = true;
    i.pressed = true;
    ev(app, cv, st, &mut i);
    i.down = false;
    i.released = true;
    ev(app, cv, st, &mut i);
}

#[test]
fn master_toggle_and_nav() {
    let (mut app, mut cv, mut st) = setup();
    // settle layout
    let mut i = Input::default();
    ev(&mut app, &mut cv, &mut st, &mut i);
    assert!(app.cfg.enabled);
    // master toggle: x = SIDE+32 + w - 24 - 42 .. ; hero card y ≈ header end. Find by scanning.
    let mut hit = false;
    'outer: for y in (150..330).step_by(4) {
        for x in [780.0f32, 790.0, 800.0, 806.0] {
            let (mut a2, mut c2, mut s2) = setup();
            let mut i2 = Input::default();
            ev(&mut a2, &mut c2, &mut s2, &mut i2);
            click(&mut a2, &mut c2, &mut s2, x, y as f32);
            if !a2.cfg.enabled {
                assert!(a2.out.contains(&Out::Apply { final_: true }));
                hit = true;
                break 'outer;
            }
        }
    }
    assert!(hit, "master toggle not found");
    // nav: scan the sidebar until the Widgets item is hit
    let mut got = false;
    for y in (70..600).step_by(6) {
        click(&mut app, &mut cv, &mut st, 100.0, y as f32);
        if app.page == Page::Widgets {
            got = true;
            break;
        }
    }
    assert!(got, "Widgets nav item not found");
}

#[test]
fn slider_drag_live_then_final() {
    let (mut app, mut cv, mut st) = setup();
    let mut i = Input::default();
    ev(&mut app, &mut cv, &mut st, &mut i);
    app.set_page(Page::Glass);
    ev(&mut app, &mut cv, &mut st, &mut i);
    // tint strength slider row: find by dragging across candidate rows
    let mut found = false;
    for scroll in [0.0f32, 400.0, 600.0] { for y in (100..640).step_by(3) {
        let (mut a, mut c, mut s) = setup();
        let mut j = Input::default();
        a.set_page(Page::Glass);
        ev(&mut a, &mut c, &mut s, &mut j);
        a.set_scroll(scroll);
        ev(&mut a, &mut c, &mut s, &mut j);
        ev(&mut a, &mut c, &mut s, &mut j);
        let y = y as f32;
        let mut k = Input { mx: 700.0, my: y, inside: true, down: true, pressed: true, ..Default::default() };
        ev(&mut a, &mut c, &mut s, &mut k);
        k.mx = 840.0;
        ev(&mut a, &mut c, &mut s, &mut k);
        let live = a.out.iter().any(|o| *o == Out::Apply { final_: false });
        k.down = false;
        k.released = true;
        ev(&mut a, &mut c, &mut s, &mut k);
        let fin = a.out.iter().any(|o| *o == Out::Apply { final_: true });
        if live && fin && a.cfg.opacity != 66 {
            found = true;
            break;
        }
    } if found { break; } }
    assert!(found, "opacity slider did not produce live + final applies");
}

#[test]
fn add_widget_and_textbox() {
    let (mut app, mut cv, mut st) = setup();
    app.set_page(Page::Widgets);
    let n0 = app.wdoc.count();
    // click every chip row position until a widget is added
    let mut i = Input::default();
    ev(&mut app, &mut cv, &mut st, &mut i);
    // v0.5: the gallery tiles have an "Add" button at their right edge
    let mut added = false;
    'outer: for scroll in [560.0, 760.0, 960.0] {
        app.set_scroll(scroll);
        ev(&mut app, &mut cv, &mut st, &mut i);
        for x in [420.0, 640.0, 860.0] {
            for y in (44..640).step_by(6) {
                click(&mut app, &mut cv, &mut st, x, y as f32);
                app.set_scroll(scroll);
                if app.wdoc.count() > n0 {
                    added = true;
                    break 'outer;
                }
            }
        }
    }
    assert!(added, "no gallery Add button found");
}

// v0.4.1 CPU audit: with no input, every page must stop animating quickly (otherwise the
// settings window repaints at ~60 fps forever). Also after hovering things and moving away.
#[test]
fn animations_settle_when_idle() {
    for page in [Page::Home, Page::Themes, Page::Glass, Page::Widgets, Page::Dock, Page::Optimize, Page::Perf, Page::About] {
        let (mut app, mut cv, mut st) = setup();
        app.page = page;
        let mut i = Input { mx: 500.0, my: 300.0, inside: true, ..Default::default() };
        ev(&mut app, &mut cv, &mut st, &mut i);
        // wiggle the mouse over the content, then leave the window
        for k in 0..40 {
            i.mx = 260.0 + (k as f32) * 15.0;
            i.my = 120.0 + (k as f32) * 11.0;
            ev(&mut app, &mut cv, &mut st, &mut i);
        }
        i.inside = false;
        i.mx = -10.0;
        i.my = -10.0;
        let mut frames = 0;
        loop {
            st.dt = 0.016;
            ev(&mut app, &mut cv, &mut st, &mut i);
            frames += 1;
            if !st.animating {
                break;
            }
            assert!(frames < 200, "page {:?} still animating after {} idle frames", page, frames);
        }
        // idle frames must not ask the host to apply/save anything (that would wake Explorer)
        app.out.clear();
        for _ in 0..5 {
            ev(&mut app, &mut cv, &mut st, &mut i);
        }
        assert!(app.out.is_empty(), "page {:?} emits requests while idle", page);
    }
}

#[test]
fn theme_and_dock_pages_emit() {
    let (mut app, mut cv, mut st) = setup();
    app.set_page(Page::Themes);
    let mut i = Input::default();
    ev(&mut app, &mut cv, &mut st, &mut i);
    ev(&mut app, &mut cv, &mut st, &mut i);
    // Frost tile is bottom-left of the 2x2 grid
    let mut ok = false;
    for y in (380..640).step_by(8) {
        click(&mut app, &mut cv, &mut st, 420.0, y as f32);
        if app.cfg.theme == "frost" {
            ok = true;
            break;
        }
    }
    assert!(ok, "Frost theme tile not clickable");
    assert_eq!(app.cfg.explorer_style, "frost");
    assert!(app.out.contains(&Out::Dock { final_: true }));
    // Dock page: master toggle flips dock.toml
    let (mut app, mut cv, mut st) = setup();
    app.set_page(Page::Dock);
    ev(&mut app, &mut cv, &mut st, &mut i);
    let was = app.ddoc.enabled();
    let mut ok = false;
    for y in (100..300).step_by(4) {
        click(&mut app, &mut cv, &mut st, 792.0, y as f32);
        if app.ddoc.enabled() != was {
            ok = true;
            break;
        }
    }
    assert!(ok, "dock master toggle not found");
}

#[test]
fn hand_change_makes_style_custom() {
    let mut c = danger_ui::config::Config::default();
    assert_eq!(c.matching_style(), "gallery");
    c.opacity = 40;
    assert_eq!(c.matching_style(), "custom");
    c.apply_style("clear");
    assert_eq!(c.matching_style(), "clear");
}

// Optimize: a tab asks for its data once (lazy), and a tab chip switches tabs.
#[test]
fn optimize_tabs_load_lazily() {
    use danger_ui::optimize::{Cmd, Tab};
    use danger_ui::Action;
    let (mut app, mut cv, mut st) = setup();
    app.set_page(Page::Optimize);
    let mut i = Input::default();
    ev(&mut app, &mut cv, &mut st, &mut i);
    assert!(app.out.contains(&Out::Action(Action::Opt(Cmd::Load(Tab::Overview)))));
    app.out.clear();
    ev(&mut app, &mut cv, &mut st, &mut i);
    assert!(app.out.is_empty(), "a loaded tab does not ask again");
    let mut ok = false;
    'outer: for y in (140..236).step_by(6) {
        for x in (240..800).step_by(30) {
            click(&mut app, &mut cv, &mut st, x as f32, y as f32);
            if app.opt.tab == Tab::Cleanup {
                ok = true;
                break 'outer;
            }
        }
    }
    assert!(ok, "Cleanup tab chip not found");
    ev(&mut app, &mut cv, &mut st, &mut i);
    assert!(app.out.contains(&Out::Action(Action::Opt(Cmd::Load(Tab::Cleanup)))));
}
