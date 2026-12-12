//! Integration tests for `include_css!`.

use zgui_view_macro::include_css;

const SINGLE: &str = include_css!("fixtures/a.css");
const MULTI: &str = include_css!("fixtures/a.css", "fixtures/b.css",);

#[path = "fixtures/nested.rs"]
mod nested;

#[test]
fn include_css_embeds_single_and_joined_stylesheets() {
    assert_eq!(SINGLE, include_str!("fixtures/a.css"));
    assert_eq!(
        MULTI,
        concat!(
            include_str!("fixtures/a.css"),
            "\n",
            include_str!("fixtures/b.css"),
        )
    );
}

#[test]
fn include_css_resolves_relative_to_nested_module_file() {
    assert_eq!(nested::SHEET, include_str!("fixtures/a.css"));
}
