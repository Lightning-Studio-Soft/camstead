//! Only person, vehicle and pet classes name what YOLOX finds (ADR 0113):
//! the farm and wild animals COCO knows name nothing, and a dog the model
//! also takes for a cow stays a dog. The rows are a fixture, so this runs
//! without the model.

use camstead_ai::detect::{CLASSES, COCO_CLASSES, Kind, decode};
use serde_json::Value;

#[test]
fn only_person_vehicle_and_pet_classes_name_things() {
    let fixture: Value = serde_json::from_str(include_str!("fixtures/yolox_classes.json")).expect("the fixture is JSON");
    let side = fixture["side"].as_u64().unwrap() as usize;
    let threshold = fixture["threshold"].as_f64().unwrap() as f32;
    let rows: usize = [8, 16, 32].iter().map(|s| (side / s) * (side / s)).sum();
    let cols = 5 + COCO_CLASSES;
    let mut v = vec![0.0f32; rows * cols];
    let mut expected: Vec<(&str, Kind)> = Vec::new();
    for a in fixture["anchors"].as_array().unwrap() {
        let row = a["row"].as_u64().unwrap() as usize;
        let p = &mut v[row * cols..(row + 1) * cols];
        // The middle of its cell, one cell wide: boxes don't overlap.
        p[0] = 0.5;
        p[1] = 0.5;
        p[4] = a["obj"].as_f64().unwrap() as f32;
        for (class, score) in a["scores"].as_object().unwrap() {
            p[5 + class.parse::<usize>().unwrap()] = score.as_f64().unwrap() as f32;
        }
        if let Some(label) = a["expect"].as_str() {
            let kind = CLASSES.iter().find(|(_, l, _)| *l == label).map(|(_, _, k)| *k);
            expected.push((label, kind.unwrap_or_else(|| panic!("{label} isn't a kept class"))));
        }
    }

    let found = decode(&[1, rows, cols], &v, side, (side as f32, side as f32), threshold).unwrap();
    let mut got: Vec<(&str, Kind)> = found.iter().map(|f| (f.label, f.kind)).collect();
    got.sort();
    expected.sort();
    assert_eq!(got, expected);
    assert!(got.contains(&("dog", Kind::Pet)), "the dog taken for a cow is a dog");
    for (_, label, _) in CLASSES {
        assert!(
            !["bird", "horse", "sheep", "cow", "elephant", "bear", "zebra", "giraffe"].contains(label),
            "{label} names no event"
        );
    }
}

#[test]
fn a_short_or_odd_output_is_an_error() {
    let cols = 5 + COCO_CLASSES;
    assert!(decode(&[1, 84, 6], &[0.0; 84 * 6], 64, (64.0, 64.0), 0.35).is_err());
    assert!(decode(&[1, 10, cols], &vec![0.0; 10 * cols], 64, (64.0, 64.0), 0.35).is_err());
    assert!(decode(&[1, 84, cols], &[0.0; 4], 64, (64.0, 64.0), 0.35).is_err());
}
