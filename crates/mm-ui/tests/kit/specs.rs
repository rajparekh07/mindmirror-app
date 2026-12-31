//! The kit's specs: every one is complete, its example works, it has a gallery scene, and
//! every scene draws.

use super::*;

#[test]
fn every_spec_is_complete_and_named_once() {
    let mut names: Vec<&str> = KIT.iter().map(|s| s.name).collect();
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), KIT.len(), "kit names are unique");
    for s in KIT {
        assert!(mm_ui::is_component_id(s.name), "{} is a plain name", s.name);
        assert!(
            !mm_ui::catalog::BASIC_COMPONENTS.contains(&s.name),
            "{} doesn't shadow a basic component",
            s.name
        );
        assert!(
            s.purpose.ends_with('.') && s.purpose.len() < 120,
            "{}: one-line purpose",
            s.name
        );
        assert!(!s.props.is_empty(), "{}: props", s.name);
        assert!(
            s.guide_line().starts_with(&format!("{}: ", s.name)),
            "{}: guide line",
            s.name
        );
    }
}

#[test]
fn every_spec_example_parses_applies_and_uses_its_component() {
    for s in KIT {
        let msg = s.example_message(SURFACE);
        let payload = match parse_ui_show(&msg, &Limits::default()) {
            Ok(p) => p,
            Err(e) => panic!("{}'s example doesn't parse:\n{e}", s.name),
        };
        let mut note = NoteSurfaces::new(Limits::default());
        if let Err(e) = note.apply(&agent(), &payload) {
            panic!("{}'s example doesn't apply:\n{e}", s.name);
        }
        let surface = note.get(SURFACE).expect("example surface");
        assert!(
            surface
                .components
                .values()
                .any(|c| c.type_name() == s.name && matches!(c.kind, Kind::Kit(_))),
            "{}'s example uses {}",
            s.name,
            s.name
        );
    }
}

#[test]
fn every_kit_component_has_a_gallery_scene() {
    let scenes: Vec<String> = KIT.iter().map(|s| s.name.to_lowercase()).collect();
    assert_eq!(
        scenes,
        KIT_SCENES.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
        "KIT_SCENES (tests/common/gallery.rs) and the gallery example's scene list follow KIT"
    );
    let fixture_names: Vec<&str> = fixtures().into_iter().map(|(n, _)| n).collect();
    for scene in KIT_SCENES {
        assert!(fixture_names.contains(scene), "{scene} has a fixture");
    }
}

#[test]
fn kit_components_need_mindmirrors_catalog() {
    let v = json!({"version": "1.0", "createSurface": {
        "surfaceId": "plain",
        "catalogId": BASIC_CATALOG_ID,
        "components": [{"id": "root", "component": "Switch", "label": "On", "value": true}]
    }});
    let payload = parse(v);
    let mut note = NoteSurfaces::new(Limits::default());
    let err = note.apply(&agent(), &payload).unwrap_err();
    assert!(
        format!("{err}").contains("Switch"),
        "names the component:\n{err}"
    );
}

#[test]
fn the_unknown_component_message_lists_the_kit() {
    let err = parse_err(create("s", json!([{"id": "root", "component": "Sparkle"}])));
    assert_has(&err, ErrorCode::Catalog, "Combobox");
    assert_has(&err, ErrorCode::Catalog, "Rating");
}

#[test]
fn every_kit_scene_draws_light_and_dark() {
    for scene_name in KIT_SCENES {
        for dark in [false, true] {
            let mut rt = scene(scene_name);
            rt.state.dark = dark;
            rt.invalidate();
            settle(&mut rt);
            assert!(rt.find(&k("root")).is_some(), "{scene_name} draws its root");
        }
    }
}
