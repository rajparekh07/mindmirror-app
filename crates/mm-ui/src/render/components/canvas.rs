//! Drawing a Canvas: the picture or the script's drawing, its Run, Stop and Restart buttons,
//! and the line that says why a script stopped.

use rune::{El, col, el, row, text};
use rune_kit::{Button as KitButton, ButtonVariant as KitVariant};

use super::super::canvas::{CANVAS_FIRST_WIDTH, CanvasPlace, dispatch, key_event};
use super::super::look::CAPTION;
use super::Ctx;
use crate::Component;
use crate::component::canvas::Canvas;
use crate::eval::Scope;

impl<'a, S: 'static> Ctx<'a, S> {
    /// A Canvas: the agent's SVG, or what its script draws, clipped to its own box. With a
    /// script, pointer and key events go to the script; with only `svg`, it's a picture.
    pub(super) fn canvas(&self, comp: &Component, cv: &Canvas, scope: &Scope, inst: &str) -> El {
        let key = self.ikey(inst);
        let runs = &self.ui.canvases;
        let height = cv.height;
        let picture = || {
            cv.svg
                .as_ref()
                .and_then(|s| scope.string(s))
                // A script an agent changed hasn't drawn yet: the drawing from before it.
                .or_else(|| cv.script.as_ref().and_then(|_| runs.last_svg(&key)))
                .map(|s| std::sync::Arc::<[u8]>::from(s.into_bytes()))
                .ok_or_else(String::new)
        };
        // A script runs only when it's live: not inside a list template, and not on a paused
        // card (kept, or in a note where a script misbehaved) until the user presses Run.
        let in_list = inst.contains('@');
        let paused = cv
            .script
            .as_ref()
            .is_some_and(|sc| runs.needs_run(&key, sc, cv.state.as_ref(), cv.paused));
        let live = cv.script.as_ref().filter(|_| !in_list && !paused);
        let wait = self
            .look
            .images
            .as_ref()
            .is_some_and(|i| i.wait_for_scripts());
        let svg: Result<std::sync::Arc<[u8]>, String> = match live {
            // Still loading: an empty box, or the last drawing, until it's ready.
            Some(script) => runs
                .render(
                    &key,
                    script,
                    cv.state.as_ref(),
                    height,
                    self.look.dark,
                    wait,
                )
                .and_then(|svg| svg.ok_or_else(String::new)),
            None if in_list && cv.script.is_some() => {
                runs.touch(&key);
                Err("A drawing with a script can't sit in a list.".to_string())
            }
            None => {
                runs.touch(&key);
                picture()
            }
        };
        let width = runs.width(&key).unwrap_or(CANVAS_FIRST_WIDTH);
        let mut shown = None;
        let mut error = None;
        match &svg {
            Ok(bytes) if bytes.len() > mm_sandbox::Limits::default().max_svg_bytes => {
                error = Some("The drawing is too big to show.".to_string());
            }
            Ok(bytes) => {
                if let Some(images) = self.look.images.as_ref() {
                    match runs.picture(&key, bytes, [width, height], images.as_ref()) {
                        Ok(px) => shown = px,
                        Err(e) => error = Some(format!("The drawing isn't valid SVG: {e}")),
                    }
                }
            }
            // A bound svg that hasn't arrived draws an empty box.
            Err(e) if e.is_empty() => {}
            Err(e) => error = Some(e.clone()),
        }
        let label = cv
            .label
            .as_ref()
            .and_then(|l| scope.string(l))
            .unwrap_or_else(|| "Drawing".to_string());
        let lens = self.lens;
        let layout_key = key.clone();
        let visible_key = key.clone();
        let mut body = col()
            .key(self.el_key(inst))
            .w_full()
            .h(height)
            .clip_rounded(8.0)
            .role("img")
            .label(label)
            .on_layout(move |s: &mut S, r: [f32; 4]| {
                let ui = lens(s);
                if ui.canvases.set_width(&layout_key, r[2]) {
                    ui.bump();
                }
            })
            // An animation runs only while its canvas is on screen.
            .on_visible(move |s: &mut S, on: bool, _tx: &mut rune::Tx| {
                lens(s).canvases.set_visible(&visible_key, on);
            });
        body = match (&error, shown) {
            (Some(msg), _) => body
                .fill(self.kit().c.layer_01)
                .border(1.0, self.kit().c.border_muted)
                .padding(12.0)
                .child(
                    text(msg.chars().take(240).collect::<String>())
                        .font(CAPTION)
                        .color(self.look.secondary)
                        .wrap()
                        .key(format!("{}/error", self.el_key(inst))),
                ),
            (None, Some(px)) => body.child(
                el().pixels_fit(&px, rune::SurfaceFit::Fit)
                    .w_full()
                    .h(height)
                    .a11y_hidden(),
            ),
            (None, None) => body,
        };
        runs.set_drawn_error(&key, error);
        if paused {
            let run_key = key.clone();
            let run_script = cv.script.clone().unwrap_or_default();
            let run_state = cv.state.clone();
            let run = KitButton::new("Run")
                .variant(KitVariant::Outline)
                .on_press(move |s: &mut S| {
                    let ui = lens(s);
                    ui.canvases.start(&run_key, &run_script, run_state.as_ref());
                    ui.bump();
                })
                .build(self.kit())
                .key(format!("{}/run", self.el_key(inst)));
            return col().w_full().gap(6.0).child(body).child(
                row().gap(8.0).child(run).child(
                    text("This drawing has a script. Run it to use it.")
                        .font(CAPTION)
                        .color(self.look.secondary),
                ),
            );
        }
        if live.is_none() {
            return body;
        }
        let place = CanvasPlace {
            surface_id: self.surface.id.clone(),
            component_id: comp.id.clone(),
            key: key.clone(),
        };
        let (p_drag, p_move, p_hover, p_key) = (place.clone(), place.clone(), place.clone(), place);
        let body = body
            .focusable(true)
            .on_drag(move |s: &mut S, d: &mut rune::Drag, _tx| {
                let ev = match d.phase {
                    rune::Phase::Down => mm_sandbox::CanvasEvent::Down {
                        x: d.x,
                        y: d.y,
                        button: 0,
                    },
                    rune::Phase::Move => mm_sandbox::CanvasEvent::Move { x: d.x, y: d.y },
                    rune::Phase::Up if d.cancelled => mm_sandbox::CanvasEvent::Leave,
                    rune::Phase::Up => mm_sandbox::CanvasEvent::Up {
                        x: d.x,
                        y: d.y,
                        button: 0,
                    },
                };
                dispatch(lens(s), &p_drag, ev);
            })
            .on_pointer_move_local(move |s: &mut S, p: rune::PointerEvent, _tx| {
                let ui = lens(s);
                // While pressed, the drag handler reports moves.
                if !ui.canvases.pressing(&p_move.key) {
                    dispatch(
                        ui,
                        &p_move,
                        mm_sandbox::CanvasEvent::Move { x: p.x, y: p.y },
                    );
                }
            })
            .on_hover_change(move |s: &mut S, inside: bool, _tx| {
                if !inside {
                    let ui = lens(s);
                    if !ui.canvases.pressing(&p_hover.key) {
                        dispatch(ui, &p_hover, mm_sandbox::CanvasEvent::Leave);
                    }
                }
            })
            .on_key(
                move |s: &mut S, k: &rune::KeyEvent, _tx| match key_event(k) {
                    Some(ev) => {
                        dispatch(lens(s), &p_key, ev);
                        true
                    }
                    None => false,
                },
            );
        // An animation stopped for being slow keeps its drawing, says why, and can go again.
        let Some(why) = runs.stalled(&key) else {
            return body;
        };
        let restart_key = key.clone();
        let restart = KitButton::new("Restart")
            .variant(KitVariant::Outline)
            .on_press(move |s: &mut S| {
                let ui = lens(s);
                ui.canvases.restart_animation(&restart_key);
                ui.bump();
            })
            .build(self.kit())
            .key(format!("{}/restart", self.el_key(inst)));
        col().w_full().gap(6.0).child(body).child(
            row().gap(8.0).items_center().child(restart).child(
                text(why)
                    .font(CAPTION)
                    .color(self.look.secondary)
                    .wrap()
                    .key(format!("{}/stopped", self.el_key(inst))),
            ),
        )
    }
}
