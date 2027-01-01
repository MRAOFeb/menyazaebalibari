use super::{Editor, controls::*};
use crate::config::{Config, Corner, MapLayer, MapVisibility, Module, Preset, Side};
use gtk4::{self as gtk, Box, prelude::*};

// The swatches keep their individual palette when the rest of GTK is retinted.
fn sample(preset: Preset) -> gtk::DrawingArea {
    let area = gtk::DrawingArea::builder()
        .content_width(76)
        .content_height(54)
        .hexpand(true)
        .build();
    area.set_draw_func(move |_, cr, width, height| {
        let c = gtk::gdk::RGBA::parse(preset.color()).unwrap();
        let color = |v: f64| {
            cr.set_source_rgb(
                v * c.red() as f64,
                v * c.green() as f64,
                v * c.blue() as f64,
            )
        };
        cr.scale(width as f64 / 100., height as f64 / 54.);
        let rect = |x: f64, y: f64, w: f64, h: f64, v| {
            cr.new_sub_path();
            let r = h.min(w).min(6.) / 2.;
            for (n, (a, b)) in [
                (x + w - r, y + h - r),
                (x + r, y + h - r),
                (x + r, y + r),
                (x + w - r, y + r),
            ]
            .into_iter()
            .enumerate()
            {
                let a0 = n as f64 * std::f64::consts::FRAC_PI_2;
                cr.arc(a, b, r, a0, a0 + std::f64::consts::FRAC_PI_2);
            }
            cr.close_path();
            color(v);
            let _ = cr.fill();
        };
        rect(0., 0., 100., 54., 0.085);
        rect(87., 4., 9., 46., 0.21);
        rect(89., 7., 5., 6., 0.92);
        for i in 0..3 {
            rect(90., 31. + 5. * i as f64, 3., 3., 0.7);
        }
        rect(11., 9., 43., 29., 0.34);
        rect(16., 14., 15., 2., 0.84);
        rect(16., 19., 24., 2., 0.58);
        rect(29., 20., 46., 25., 1.);
        rect(30., 21., 44., 23., 0.18);
        rect(35., 26., 11., 13., 0.77);
        rect(49., 27., 17., 2., 0.72);
        rect(49., 32., 11., 2., 0.4);
    });
    area
}

pub(super) fn theme(s: &Editor, page: &Box, c: &Config) {
    let t = &c.theme;
    let palettes = line(8);
    palettes.set_homogeneous(true);
    let accent = gtk::Entry::new();
    accent.set_placeholder_text(Some(t.preset.color()));
    accent.set_text(t.accent.as_deref().unwrap_or(""));
    accent.set_width_chars(10);
    accent.set_max_length(7);
    let mut group = None;
    for (preset, name) in Preset::ALL
        .into_iter()
        .zip(["Gold", "Glacier", "Iris", "Moss"])
    {
        let tile = gtk::ToggleButton::new();
        if group.is_none() {
            group = Some(tile.clone());
        } else {
            tile.set_group(group.as_ref());
        }
        tile.add_css_class("editor-preset");
        let content = stack(6, "editor-sample");
        content.append(&sample(preset));
        let title = label(name, "editor-name");
        title.set_xalign(0.5);
        content.append(&title);
        tile.set_child(Some(&content));
        tile.set_active(t.preset == preset);
        let field = accent.clone();
        let s = s.clone();
        tile.connect_clicked(move |_| {
            s.edit(|c| {
                c.theme.preset = preset;
                c.theme.accent = None;
            });
            field.set_placeholder_text(Some(preset.color()));
            field.set_text("");
        });
        palettes.append(&tile);
    }
    page.append(&palettes);
    let basic = card(page);
    let color = line(9);
    let swatch = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    swatch.add_css_class("accent-swatch");
    swatch.set_valign(gtk::Align::Center);
    color.append(&swatch);
    color.append(&accent);
    let edit = s.clone();
    accent.connect_changed(move |a| {
        edit.edit(|c| c.theme.accent = (!a.text().is_empty()).then(|| a.text().to_string()))
    });
    row(&basic, "Accent color · #RRGGBB", &color);
    let font = gtk::Entry::new();
    font.set_text(&t.font);
    font.set_width_chars(25);
    font.set_max_length(120);
    let edit = s.clone();
    font.connect_changed(move |a| edit.edit(|c| c.theme.font = a.text().to_string()));
    row(&basic, "Panel font", &font);
    step(s, &basic, "Corner radius, px", t.radius, (0, 24), |c, v| {
        c.theme.radius = v
    });
    toggle(s, &basic, "Interface animations", t.animations, |c, v| {
        c.theme.animations = v
    });
    note(
        page,
        "The accent applies to the panel, minimap and control center. Clear it to restore the preset color.",
    );
}

pub(super) fn bar(s: &Editor, page: &Box, c: &Config) {
    let b = &c.bar;
    let basic = card(page);
    toggle(s, &basic, "Show panel", b.enabled, |c, v| c.bar.enabled = v);
    choices(
        s,
        &basic,
        "Screen edge",
        &["Left", "Right"],
        usize::from(b.position == Side::Right),
        |c, v| c.bar.position = if v == 0 { Side::Left } else { Side::Right },
    );
    let hide = toggle(
        s,
        &basic,
        "Auto-hide until the pointer reaches the edge",
        b.autohide,
        |c, v| c.bar.autohide = v,
    );
    let reserve = toggle(
        s,
        &basic,
        "Reserve space for the panel",
        b.reserve_space,
        |c, v| c.bar.reserve_space = v,
    );
    hide.bind_property("active", &reserve, "sensitive")
        .invert_boolean()
        .sync_create()
        .build();
    let size = card(page);
    step(s, &size, "Width, px", b.width, (48, 128), |c, v| {
        c.bar.width = v
    });
    step(
        s,
        &size,
        "Top and bottom margins, px",
        b.margin,
        (0, 96),
        |c, v| c.bar.margin = v,
    );
    step(s, &size, "Group spacing, px", b.spacing, (0, 24), |c, v| {
        c.bar.spacing = v
    });
    step(
        s,
        &size,
        "Background opacity, %",
        (b.opacity * 100.).round() as i32,
        (0, 100),
        |c, v| c.bar.opacity = v as f64 / 100.,
    );
    page.append(&label("DriftWM workspace controls", "editor-heading"));
    let controls = card(page);
    toggle(
        s,
        &controls,
        "Keyboard layout switch",
        b.show_layout,
        |c, v| c.bar.show_layout = v,
    );
    toggle(
        s,
        &controls,
        "Overview button and zoom controls",
        b.show_overview,
        |c, v| c.bar.show_overview = v,
    );
    note(
        page,
        "The floating minimap works without the panel. Run menyazaebalibari --settings to bring the panel back.",
    );
}

pub(super) fn map(s: &Editor, page: &Box, c: &Config) {
    let m = &c.minimap;
    let basic = card(page);
    let enabled = toggle(s, &basic, "Show minimap", m.enabled, |c, v| {
        c.minimap.enabled = v
    });
    let compact = toggle(s, &basic, "Compact map on the panel", m.compact, |c, v| {
        c.minimap.compact = v
    });
    let floating = toggle(s, &basic, "Floating map", m.floating, |c, v| {
        c.minimap.floating = v
    });
    let options = stack(14, "map-options");
    page.append(&options);
    for control in [&compact, &floating] {
        enabled
            .bind_property("active", control, "sensitive")
            .sync_create()
            .build();
    }
    enabled
        .bind_property("active", &options, "sensitive")
        .sync_create()
        .build();

    let desktop = stack(14, "map-floating");
    options.append(&desktop);
    floating
        .bind_property("active", &desktop, "sensitive")
        .sync_create()
        .build();
    let behavior = card(&desktop);
    choices(
        s,
        &behavior,
        "Visibility",
        &["In overview", "Always", "Outside overview", "On demand"],
        MapVisibility::ALL
            .iter()
            .position(|&v| v == m.visibility)
            .unwrap(),
        |c, v| c.minimap.visibility = MapVisibility::ALL[v],
    );
    choices(
        s,
        &behavior,
        "Layer",
        &["Below windows", "Above windows", "Overlay · above panels"],
        MapLayer::ALL.iter().position(|&v| v == m.layer).unwrap(),
        |c, v| c.minimap.layer = MapLayer::ALL[v],
    );
    toggle(
        s,
        &behavior,
        "Show over fullscreen windows",
        m.show_in_fullscreen,
        |c, v| c.minimap.show_in_fullscreen = v,
    );
    toggle(
        s,
        &behavior,
        "Pass clicks through to windows",
        m.click_through,
        |c, v| c.minimap.click_through = v,
    );
    toggle(
        s,
        &behavior,
        "Hide on an empty canvas",
        m.hide_when_empty,
        |c, v| c.minimap.hide_when_empty = v,
    );
    note(
        &desktop,
        "Toggle the floating map with menyazaebalibari --toggle-minimap.",
    );

    let size = card(&desktop);
    choices(
        s,
        &size,
        "Position",
        &["Bottom left", "Bottom right", "Top left", "Top right"],
        Corner::ALL.iter().position(|&p| p == m.position).unwrap(),
        |c, v| c.minimap.position = Corner::ALL[v],
    );
    step(s, &size, "Width, px", m.width, (112, 600), |c, v| {
        c.minimap.width = v
    });
    step(s, &size, "Height, px", m.height, (80, 420), |c, v| {
        c.minimap.height = v
    });
    step(s, &size, "Edge margin, px", m.margin, (0, 120), |c, v| {
        c.minimap.margin = v
    });
    step(
        s,
        &size,
        "Opacity, %",
        (m.opacity * 100.).round() as i32,
        (10, 100),
        |c, v| c.minimap.opacity = v as f64 / 100.,
    );

    let extra = card(&options);
    toggle(
        s,
        &extra,
        "App icons on the floating map",
        m.show_icons,
        |c, v| c.minimap.show_icons = v,
    );
    toggle(s, &extra, "Viewport outline", m.show_viewport, |c, v| {
        c.minimap.show_viewport = v
    });
    toggle(
        s,
        &extra,
        "Window titles on hover",
        m.show_tooltips,
        |c, v| c.minimap.show_tooltips = v,
    );
    note(
        page,
        if !c.bar.enabled || !c.bar.contains(Module::Workspace) {
            "The compact map needs a visible panel with the Map and keyboard layout module. The floating map works independently."
        } else {
            "For a standalone map, preview Minimap only in Profiles. Run menyazaebalibari --settings to reopen settings."
        },
    );
}

pub(super) fn overview(s: &Editor, page: &Box, c: &Config) {
    let o = &c.overview;
    let basic = card(page);
    toggle(s, &basic, "DriftWM navigation", o.enabled, |c, v| {
        c.overview.enabled = v
    });
    toggle(s, &basic, "Arrows to nearby windows", o.arrows, |c, v| {
        c.overview.arrows = v
    });
    toggle(s, &basic, "Letter hints", o.letters, |c, v| {
        c.overview.letters = v
    });
    toggle(s, &basic, "Window titles", o.window_titles, |c, v| {
        c.overview.window_titles = v
    });
    toggle(
        s,
        &basic,
        "Outline focus and dim other windows",
        o.frames,
        |c, v| c.overview.frames = v,
    );
    toggle(s, &basic, "Shortcut strip", o.hud, |c, v| {
        c.overview.hud = v
    });
    let timing = card(page);
    step(
        s,
        &timing,
        "History length, steps",
        o.history_limit as i32,
        (0, 256),
        |c, v| c.overview.history_limit = v as usize,
    );
    step(
        s,
        &timing,
        "Letter hint timeout, seconds",
        o.timeout as i32,
        (3, 120),
        |c, v| c.overview.timeout = v as u64,
    );
    note(
        page,
        if crate::cli::helper(false).is_some() {
            "Set shortcuts and camera behavior in your DriftWM configuration."
        } else {
            "For keyboard shortcuts, install the spatial or full profile and add the DriftWM bindings."
        },
    );
}

pub(super) fn center(s: &Editor, page: &Box, c: &Config) {
    let f = &c.center;
    let basic = card(page);
    toggle(s, &basic, "Control center", f.enabled, |c, v| {
        c.center.enabled = v
    });
    step(s, &basic, "Width, px", f.width, (380, 1400), |c, v| {
        c.center.width = v
    });
    step(s, &basic, "Height, px", f.height, (250, 1200), |c, v| {
        c.center.height = v
    });
    let sections = card(page);
    toggle(s, &sections, "Quick controls", f.quick, |c, v| {
        c.center.quick = v
    });
    toggle(
        s,
        &sections,
        "Sound, microphone and brightness",
        f.sliders,
        |c, v| c.center.sliders = v,
    );
    toggle(s, &sections, "Media player", f.media, |c, v| {
        c.center.media = v
    });
    toggle(s, &sections, "System metrics", f.system, |c, v| {
        c.center.system = v
    });
    toggle(
        s,
        &sections,
        "Show metrics on the left",
        f.system_left,
        |c, v| c.center.system_left = v,
    );
    toggle(
        s,
        &sections,
        "Volume and brightness indicators",
        f.osd,
        |c, v| c.center.osd = v,
    );
}
