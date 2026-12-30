use super::*;

#[test]
fn decode_defaults_and_bounds() {
    assert_eq!(
        SearchParams::decode(&serde_json::json!({})),
        SearchParams {
            query: String::new(),
            query_type: 3,
            trend_days: 7,
            page: 1,
            required_tags: vec![],
            excluded_tags: vec![],
        }
    );
    let params = SearchParams::decode(&serde_json::json!({
        "query_type": 1, "days": 99, "page": 0,
        "tags": ["Landscape", 4, "", "Anime"],
        "excluded_tags": "nope"
    }));
    assert_eq!((params.query_type, params.trend_days, params.page), (1, 7, 1));
    assert_eq!(params.required_tags, vec!["Landscape", "", "Anime"]);
    assert!(params.excluded_tags.is_empty());
}

#[test]
fn decode_ignores_wrong_types() {
    let defaults = SearchParams::decode(&serde_json::json!({}));
    for value in [
        serde_json::json!(null),
        serde_json::json!(["query"]),
        serde_json::json!({"query": 5, "query_type": -1, "days": "3", "page": 2.5, "tags": {"a": "b"}}),
    ] {
        assert_eq!(SearchParams::decode(&value), defaults);
    }
}

#[test]
fn a_huge_page_number_does_not_wrap_around() {
    for page in [u64::from(u32::MAX) + 1, u64::MAX] {
        assert_eq!(SearchParams::decode(&serde_json::json!({"page": page})).page, u32::MAX);
    }
}

#[test]
fn text_for_steam_has_no_nul() {
    let params = SearchParams::decode(&serde_json::json!({
        "query": "sci\0fi", "tags": ["Sci\0-Fi", "\0"], "excluded_tags": ["\0Anime"]
    }));
    assert_eq!(params.query, "scifi");
    assert_eq!(params.required_tags, ["Sci-Fi", ""]);
    assert_eq!(params.excluded_tags, ["Anime"]);
}
