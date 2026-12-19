//! Optional, operator-curated order. Only the authorized list reads this file.
//! All links resolve to existing catalog IDs, never to files or arbitrary URLs.
use super::{Catalog, MAX_INDEX, read_file};
use serde::{Deserialize, Serialize};
use std::{collections::HashSet, path::Path};

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Guide {
    version: u8,
    revision: u32,
    courses: Vec<Course>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Course {
    id: String,
    title: String,
    description: String,
    lessons: Vec<Lesson>,
    sections: Vec<Section>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Lesson {
    item: String,
    title: String,
    tip: String,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Section {
    id: String,
    title: String,
    items: Vec<String>,
}

fn slug(id: &str) -> bool {
    id.len() <= 60
        && id.starts_with(|c: char| c.is_ascii_lowercase())
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

fn label(value: &str, limit: usize) -> bool {
    !value.trim().is_empty() && value.chars().count() <= limit && !value.contains(char::is_control)
}

impl Guide {
    fn valid(&self, catalog: &Catalog) -> bool {
        let ids: HashSet<_> = catalog.items.iter().map(|i| &i.id).collect();
        let mut courses = HashSet::new();
        let mut sections = HashSet::new();
        let mut filed = HashSet::new();
        if self.version != 1 || self.revision == 0 || self.courses.is_empty() {
            return false;
        }
        for course in &self.courses {
            // A tour may revisit an example from another course. In the
            // reference library each original belongs to at most one section.
            let mut steps = HashSet::new();
            if !slug(&course.id)
                || !courses.insert(&course.id)
                || !label(&course.title, 60)
                || !label(&course.description, 240)
                || course.lessons.is_empty()
                || !course.lessons.iter().all(|l| {
                    ids.contains(&l.item)
                        && steps.insert(&l.item)
                        && label(&l.title, 100)
                        && label(&l.tip, 240)
                })
            {
                return false;
            }
            for section in &course.sections {
                if !slug(&section.id)
                    || !sections.insert(&section.id)
                    || !label(&section.title, 100)
                    || section.items.is_empty()
                    || !section
                        .items
                        .iter()
                        .all(|id| ids.contains(id) && filed.insert(id))
                {
                    return false;
                }
            }
        }
        true
    }
}

// An absent or stale outline must not make the source library unavailable.
pub(super) async fn load(root: &Path, catalog: &Catalog) -> Option<Guide> {
    let bytes = read_file(&root.join("guide.json"), MAX_INDEX).await.ok()?;
    let guide: Guide = serde_json::from_slice(&bytes).ok()?;
    guide.valid(catalog).then_some(guide)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn catalog() -> Catalog {
        serde_json::from_value(json!({"version":1,"items":[{
            "id":"sample","title":"Example","summary":"","topic":"portal","date":"",
            "kind":"image","filename":"test.png","size":12,"digest":"a".repeat(64)
        }]}))
        .unwrap()
    }

    fn outline() -> serde_json::Value {
        json!({"version":1,"revision":1,"courses":[{
            "id":"start","title":"Start","description":"Take a tour",
            "lessons":[{"item":"sample","title":"Home","tip":"Try the launcher"}],
            "sections":[{"id":"screens","title":"Screens","items":["sample"]}]
        }]})
    }

    #[tokio::test]
    async fn optional_guide_preserves_order_and_only_serializes_curated_fields() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let path = root.join("guide.json");
        let index = catalog();
        assert!(load(root, &index).await.is_none());
        let mut spec = outline();
        let mut second = spec["courses"][0].clone();
        second["id"] = json!("advanced");
        second["sections"] = json!([]);
        spec["courses"].as_array_mut().unwrap().push(second);
        std::fs::write(&path, spec.to_string()).unwrap();
        assert_eq!(json!(load(root, &index).await.unwrap()), spec);
        assert!(load(root, &Catalog::default()).await.is_none());
        spec["courses"][0]["lessons"][0]["path"] = json!("other");
        std::fs::write(&path, spec.to_string()).unwrap();
        assert!(load(root, &index).await.is_none());
        std::fs::write(&path, b"invalid").unwrap();
        assert!(load(root, &index).await.is_none());
        #[cfg(unix)]
        {
            std::fs::rename(&path, root.join("other")).unwrap();
            std::fs::write(root.join("other"), outline().to_string()).unwrap();
            std::os::unix::fs::symlink(root.join("other"), path).unwrap();
            assert!(load(root, &index).await.is_none());
        }
    }

    #[test]
    fn reject_ambiguous_navigation_and_unknown_references() {
        let index = catalog();
        let spec = outline();
        let course = &spec["courses"][0];
        for (pointer, value) in [
            ("/version", json!(2)),
            ("/revision", json!(0)),
            ("/courses", json!([])),
            ("/courses", json!([course, course])),
            ("/courses/0/id", json!("../path")),
            ("/courses/0/title", json!(" ")),
            ("/courses/0/lessons", json!([])),
            (
                "/courses/0/lessons",
                json!([course["lessons"][0], course["lessons"][0]]),
            ),
            ("/courses/0/lessons/0/item", json!("unknown")),
            ("/courses/0/lessons/0/tip", json!("")),
            ("/courses/0/sections/0/id", json!("bad?name")),
            ("/courses/0/sections/0/items", json!(["other"])),
            ("/courses/0/sections/0/items", json!(["sample", "sample"])),
        ] {
            let mut invalid = spec.clone();
            *invalid.pointer_mut(pointer).unwrap() = value;
            assert!(
                !serde_json::from_value::<Guide>(invalid)
                    .unwrap()
                    .valid(&index),
                "{pointer}"
            );
        }
    }
}
