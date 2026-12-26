use std::{cell::Cell, ops::Range, rc::Rc};

use avocado_innertube::{Endpoint, Text};
use gpui_kit::{
    AnyElement, App, ElementId, FontWeight, HighlightStyle, InteractiveElement, InteractiveText, IntoElement, MouseButton, ParentElement,
    SharedString, StatefulInteractiveElement, Styled, StyledText, UnderlineStyle, div, px,
};

use super::parts::later;
use crate::actions::dispatch;

/// Formatted text: a run can be bold, or a link when it carries an endpoint. Joined into one line of text, so it wraps
/// and is cut off as a whole.
pub fn rich<'a>(id: impl Into<ElementId>, texts: impl IntoIterator<Item = &'a Text>) -> AnyElement {
    let mut joined = String::new();
    let mut bold: Vec<Range<usize>> = vec![];
    let mut links: Vec<(Range<usize>, Endpoint)> = vec![];
    for (i, text) in texts.into_iter().enumerate() {
        if i > 0 {
            joined.push_str(" • ");
        }
        for run in &text.runs {
            let start = joined.len();
            joined.push_str(&run.text);
            let range = start..joined.len();
            match &run.navigation_endpoint {
                Some(endpoint) => links.push((range, endpoint.clone())),
                None if run.bold => bold.push(range),
                None => {}
            }
        }
    }
    if bold.is_empty() && links.is_empty() {
        return SharedString::from(joined).into_any_element();
    }
    let strong = bold.into_iter().map(|range| (range, HighlightStyle { font_weight: Some(FontWeight::BOLD), ..Default::default() }));
    if links.is_empty() {
        return StyledText::new(joined).with_highlights(strong).into_any_element();
    }

    let (id, strong) = (id.into(), strong.collect::<Vec<_>>());
    later(move |window, cx| {
        let hovered = window.use_keyed_state(id.clone(), cx, |_, _| None::<usize>);
        // The text reports a click of any button, and draws again between press and release
        let pressed = window.use_keyed_state((id.clone(), "pressed"), cx, |_, _| Rc::new(Cell::new(MouseButton::Left)));
        let pressed = pressed.read(cx).clone();
        let underline = UnderlineStyle { thickness: px(1.), ..Default::default() };
        let line = hovered.read(cx).and_then(|link| links.get(link)).map(|(range, _)| range.clone());
        let mut highlights: Vec<_> = strong
            .into_iter()
            .chain(line.map(|range| (range, HighlightStyle { underline: Some(underline), ..Default::default() })))
            .collect();
        highlights.sort_by_key(|(range, _)| range.start);

        let (ranges, endpoints): (Vec<_>, Vec<_>) = links.into_iter().unzip();
        let under_pointer = ranges.clone();
        let text = InteractiveText::new("text", StyledText::new(joined).with_highlights(highlights))
            .on_click(ranges, {
                let pressed = pressed.clone();
                move |link, window, cx| {
                    if pressed.get() != MouseButton::Left {
                        return;
                    }
                    // Not also a click on the row it is in
                    cx.stop_propagation();
                    dispatch(&endpoints[link], None, window, cx);
                }
            })
            .on_hover({
                let hovered = hovered.clone();
                move |at, _, _, cx| {
                    let link = at.and_then(|at| under_pointer.iter().position(|range| range.contains(&at)));
                    set(&hovered, link, cx);
                }
            });
        div()
            .id(id)
            .min_w_0()
            .max_w_full()
            .capture_any_mouse_down(move |event, _, _| pressed.set(event.button))
            .child(text)
            .on_hover(move |inside, _, cx| {
                if !inside {
                    set(&hovered, None, cx)
                }
            })
            .into_any_element()
    })
}

/// Changes a small piece of state only when it is different, since each change draws the view again.
pub fn set<T: PartialEq + 'static>(state: &gpui_kit::Entity<T>, value: T, cx: &mut App) {
    if *state.read(cx) != value {
        state.update(cx, |state, cx| {
            *state = value;
            cx.notify();
        });
    }
}
