fn main() {
    sockel_build::Config::new()
        .local("style/")
        .prefix("livemix-")
        .layer("sockel")
        .layer_order([
            "reset",
            "elements",
            "sockel",
            "base",
            "components",
            "compositions",
            "utilities",
        ])
        .with("text-3xs", "10.5px")
        .with("text-2xs", "11px")
        .with("text-xs", "12px")
        .with("text-sm", "13px")
        .with("text-md", "14px")
        .with("space-0", "2px")
        .with("space-1", "4px")
        .with("space-2", "6px")
        .with("space-3", "10px")
        .with("space-4", "14px")
        .with("radius-xs", "3px")
        .with("radius-sm", "4px")
        .with("radius-md", "6px")
        .with("radius-lg", "8px")
        .with("control-height", "32px")
        .with("control-height-small", "26px")
        .with("toolbar-gap", "var(--space-2)")
        .with("layer-overlay", "1010")
        .with("layer-toast", "1150")
        .with("layer-tooltip", "1200")
        .with("danger", "var(--danger-color)")
        .with("warning", "var(--warning-color)")
        .with("success", "var(--success-color)")
        .with("on-accent", "var(--dark-text-color)")
        .with("surface-raised", "var(--overlay-color)")
        .with("scrim", "var(--scrim-color)")
        .with("band-chrome-ground", "color-mix(in srgb, var(--raised-color) 45%, var(--background-color))")
        .with("band-chrome-gap", "var(--space-3)")
        .with("band-search-text", "var(--text-md)")
        .with("panel-ground", "color-mix(in srgb, var(--toward-back) 10%, var(--background-color))")
        .with("panel-border", "color-mix(in srgb, transparent 40%, var(--border-color))")
        .with("panel-tint-text", "color-mix(in srgb, var(--toward-fore) 30%, var(--primary-color))")
        .with("panel-text", "var(--text-md)")
        .with("panel-space-after", "var(--space-3)")
        .with("panel-tint-space-after", "var(--space-2)")
        .with("panel-tint-radius", "var(--radius-lg)")
        .with("action-overlay-radius", "0 var(--radius-lg) var(--radius-lg) 0")
        .with("action-overlay-padding", "var(--space-2) var(--space-1)")
        .with("popover-max-width", "28rem")
        .with("menu-width", "200px")
        .with("menu-edge", "color-mix(in srgb, var(--border-color) 60%, #fff 8%)")
        .with("menu-ground", "color-mix(in srgb, var(--overlay-raised-color) 75%, var(--background-color))")
        .with("menu-shadow", "(0 10px 30px rgba(0, 0, 0, 0.5), 0 2px 6px rgba(0, 0, 0, 0.3))")
        .with("menu-padding", "var(--space-2)")
        .with("menu-text", "var(--text-sm)")
        .with("menu-item-height", "28px")
        .with("menu-item-padding", "0 8px")
        .with("menu-item-gap", "8px")
        .with("menu-item-radius", "var(--radius-sm)")
        .with("menu-item-hover-fill", "var(--raised-high-color)")
        .with("menu-item-edge", "outline")
        .with("menu-scroll-gutter", "auto")
        .with("selection-bar-ground", "color-mix(in srgb, var(--primary-color) 14%, transparent)")
        .with("selection-bar-rule", "none")
        .with("selection-bar-padding", "3px")
        .with("selection-bar-min-height", "0")
        .with("selection-bar-radius", "var(--radius-lg)")
        .with("selection-bar-margin", "0 0 var(--space-1)")
        .with("selection-bar-text", "var(--text-sm)")
        .with("selection-bar-inset-padding", "3px")
        .with("selection-bar-inset-margin", "0 var(--space-2) var(--space-2)")
        .with("selection-bar-count-ink", "color-mix(in srgb, var(--toward-fore) 30%, var(--primary-color))")
        .with("selection-bar-count-weight", "500")
        .with("selection-bar-count-padding", "var(--space-3)")
        .with("selection-bar-count-wrap", "true")
        .with("pick-row-height", "36px")
        .with("pick-row-padding", "0 var(--space-2)")
        .with("pick-row-gap", "8px")
        .with("pick-row-radius", "var(--radius-lg)")
        .with("pick-row-text", "var(--text-sm)")
        .with("pick-row-hover-fill", "color-mix(in srgb, var(--raised-color) 60%, transparent)")
        .with("pick-row-detail-ink", "var(--hint-color)")
        .with("pick-row-detail-text", "var(--text-xs)")
        .with("dialog-width", "44rem")
        .with("dialog-centred", "true")
        .with("dialog-min-height", "0")
        .with("dialog-padding", "var(--space-3)")
        .with("dialog-head-padding", "var(--space-3) var(--space-4)")
        .with("dialog-head-rule", "var(--space-px) solid var(--border)")
        .with("dialog-body-gap", "0")
        .with("dialog-title-size", "var(--text-sm)")
        .with("dialog-title-weight", "500")
        .with("dialog-shadow", "(inset 0 1px 0 0 var(--lit-edge-color), 0 2px 4px var(--shadow-contact-color), 0 12px 28px var(--shadow-color))")
        .with("focus-ring-offset", "1px")
        .with("switch-width", "30px")
        .with("switch-height", "18px")
        .with("switch-fill", "var(--sunken-color)")
        .with("switch-on-thumb", "#ffffff")
        .with("switch-thumb-inset", "3px")
        .with("button-radius", "3px")
        .with("button-gap", "0.5em")
        .with("button-content-gap", "var(--button-gap, 0.5em)")
        .with("button-press-shade", "var(--press-color)")
        .with("button-transition", "(background-color 80ms ease, color 80ms ease)")
        .with("button-line-height", "inherit")
        .with("button-text", "var(--text-sm)")
        .with("input-text", "var(--text-sm)")
        .with(
            "button-colours",
            r#"(
                secondary: (
                    fill: var(--raised-color),
                    ink: var(--text-color),
                    edge: var(--border-color),
                    hover-edge: var(--border-color),
                    hover-fill: var(--raised-high-color),
                    pressed-fill: color-mix(in srgb, var(--toward-fore) 20%, var(--primary-color)),
                    pressed-ink: var(--dark-text-color),
                    pressed-edge: var(--border-color),
                ),
                primary: (fill: var(--raised-color), ink: var(--primary-color), edge: var(--border-color), hover-edge: var(--border-color)),
                danger: (ink: var(--danger-color), edge: var(--border-color), hover-edge: var(--border-color)),
                success: (ink: var(--success-color), edge: var(--border-color), hover-edge: var(--border-color)),
                quiet: (
                    fill: transparent,
                    ink: var(--hint-color),
                    edge: transparent,
                    hover-edge: transparent,
                    hover-fill: var(--raised-color),
                    hover-ink: var(--text-color),
                    pressed-fill: color-mix(in srgb, var(--primary-color) 22%, transparent),
                    pressed-ink: color-mix(in srgb, var(--toward-fore) 30%, var(--primary-color)),
                    pressed-edge: transparent,
                ),
            )"#,
        )
        .compile();
}
