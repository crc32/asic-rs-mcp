use asic_rs_mcp::convert::{all_data_field_names, parse_data_field};

#[test]
fn data_field_names_cover_known_variants() {
    let exposed = all_data_field_names();
    assert!(exposed.contains(&"Hashrate".to_string()));
    assert!(exposed.contains(&"Pools".to_string()));
    assert_eq!(exposed.len(), 29);
}

#[test]
fn data_field_round_trip_parse() {
    for name in all_data_field_names() {
        let parsed = parse_data_field(&name).expect("parse");
        assert_eq!(parsed.to_string(), name);
    }
}
