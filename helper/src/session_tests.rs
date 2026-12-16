use super::*;

#[test]
fn ids_accept_numbers_and_strings() {
    let request = json!({"ids": ["3151551777", 3434394957_u64, "x12", -1, null]});
    assert_eq!(ids_of(&request), vec![3_151_551_777, 3_434_394_957]);
    assert!(ids_of(&json!({})).is_empty());
}

#[test]
fn preset_dependency_from_project_json() {
    let dir = std::env::temp_dir().join(format!("ricelin-steam-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let folder = dir.to_string_lossy().into_owned();

    std::fs::write(dir.join("project.json"), r#"{"title":"gndiego","dependency":"3151551777"}"#).unwrap();
    assert_eq!(project_dependency(&folder), Some(3_151_551_777));

    std::fs::write(dir.join("project.json"), r#"{"dependency":3151551777}"#).unwrap();
    assert_eq!(project_dependency(&folder), Some(3_151_551_777));

    std::fs::write(dir.join("project.json"), r#"{"title":"plain scene"}"#).unwrap();
    assert_eq!(project_dependency(&folder), None);

    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(project_dependency(&folder), None);
}
