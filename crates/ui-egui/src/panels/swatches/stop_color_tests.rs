use serde_json::json;

use super::shared::set_stop_color;

#[test]
fn a_new_stop_colour_drops_the_stops_swatch() {
    let mut stops = vec![json!({"location": 0, "color": "#000000", "swatch": "Gold"})];
    set_stop_color(&mut stops, 0, json!("#ff0000"));
    assert_eq!(stops[0]["color"], "#ff0000");
    assert!(stops[0].get("swatch").is_none());
}
