use plinth_build::{Config, Usage};

#[test]
fn every_styled_class_is_written() {
    Usage::new()
        .source(concat!(env!("CARGO_MANIFEST_DIR"), "/src"))
        .dynamic([
            "livemix-pre",
            "livemix-pre-fx",
            "livemix-post",
            "livemix-post-fx",
            "livemix-connected",
            "livemix-refused",
            "livemix-window-resize-*",
            "livemix-window-resizing-*",
            "livemix-text-primary",
        ])
        .assert_clean(
            &Config::new()
                .style(env!("PLINTH_STYLE"))
                .local("style/")
                .prefix("livemix-"),
        );
}
