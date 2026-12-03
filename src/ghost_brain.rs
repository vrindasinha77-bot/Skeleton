use crate::ghost_tags;
use parking_lot::RwLock;
use std::collections::HashMap;
use std::fs;
use std::path::Path;
use serde::Deserialize;

#[derive(Deserialize, Debug, Clone)]
#[allow(dead_code)] // Mirrors the dataset schema; some fields are not used yet.
pub struct VerseJson {
    pub id: String,
    pub chapter: u32,
    pub verse: u32,
    pub sanskrit: String,
    pub transliteration: String,
    pub english: String,
    pub english_alt: Option<String>,
}

#[derive(Deserialize, Debug)]
#[allow(dead_code)] // Mirrors the dataset schema; `source` and `total_verses` are not used yet.
pub struct GhostDatasetJson {
    pub source: String,
    pub total_verses: usize,
    pub verses: Vec<VerseJson>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct GhostNode {
    pub node_id: u32,
    pub verse_id: String,
    pub chapter: u32,
    pub verse: u32,
    pub healing_message: String,
    pub neighbors: Vec<u32>,
}

/// One verse found by `GhostBrain::tag_scores`: its score, the query tags it
/// carries, and how many tags the verse has in all.
#[derive(Debug, Clone)]
pub struct TagMatch {
    pub node: GhostNode,
    pub score: f32,
    pub matched: Vec<&'static str>,
    pub verse_tag_count: usize,
}

pub struct GhostBrain {
    nodes: RwLock<HashMap<u32, GhostNode>>,
    next_node_id: RwLock<u32>,
}

impl GhostBrain {
    pub fn new() -> Self {
        Self { nodes: RwLock::new(HashMap::new()), next_node_id: RwLock::new(0) }
    }

    pub fn load_ghost_dataset<P: AsRef<Path>>(path: P) -> Result<Self, Box<dyn std::error::Error>> {
        let content = fs::read_to_string(path)?;
        let dataset: GhostDatasetJson = serde_json::from_str(&content)?;
        let brain = Self::new();
        for v in dataset.verses {
            let mut id_lock = brain.next_node_id.write();
            let node_id = *id_lock;
            *id_lock += 1;
            drop(id_lock);

            let node = GhostNode {
                node_id,
                verse_id: v.id,
                chapter: v.chapter,
                verse: v.verse,
                healing_message: v.english,
                neighbors: Vec::new(),
            };
            brain.nodes.write().insert(node_id, node);
        }
        let total = brain.nodes.read().len();
        for i in 0..(total as u32) {
            if i + 1 < total as u32 { let _ = brain.add_edge(i, i + 1); }
        }
        Ok(brain)
    }

    pub fn add_node(&self, verse_id: String, chapter: u32, verse: u32, healing_message: String) -> u32 {
        let mut id_lock = self.next_node_id.write();
        let node_id = *id_lock;
        *id_lock += 1;
        drop(id_lock);

        let node = GhostNode { node_id, verse_id, chapter, verse, healing_message, neighbors: Vec::new() };
        self.nodes.write().insert(node_id, node);
        node_id
    }

    pub fn add_edge(&self, from: u32, to: u32) -> Result<(), &'static str> {
        let nodes = self.nodes.read();
        if !nodes.contains_key(&from) || !nodes.contains_key(&to) { return Err("Node not found"); }
        drop(nodes);
        let mut nodes_write = self.nodes.write();
        if let Some(node) = nodes_write.get_mut(&from) {
            if !node.neighbors.contains(&to) { node.neighbors.push(to); }
        }
        Ok(())
    }

    /// The best verse for `query` by tag-weighted scoring (see `tag_scores`).
    #[allow(dead_code)] // The endpoints rank a theme's verses with `tag_scores` instead.
    pub fn find_by_keyword(&self, query: &str) -> Option<GhostNode> {
        self.tag_scores(query).into_iter().next().map(|m| m.node)
    }

    /// Tag-weighted search. The query is parsed into weighted emotional tags
    /// (`ghost_tags::query_tags`); each verse scores the summed weight of the
    /// query tags in its manual tag list (`ghost_tags::verse_tags`). Verses
    /// that match nothing are left out. Best first; on a tie the more focused
    /// verse (fewer tags) wins, then the earlier verse.
    pub fn tag_scores(&self, query: &str) -> Vec<TagMatch> {
        let wanted = ghost_tags::query_tags(query);
        if wanted.is_empty() {
            return Vec::new();
        }
        let weight_of = |tag: &str| wanted.iter().find(|(w, _)| *w == tag).map(|(_, x)| *x);
        let nodes = self.nodes.read();
        let mut matches: Vec<TagMatch> = nodes
            .values()
            .filter_map(|node| {
                let tags = ghost_tags::verse_tags(node.chapter, node.verse);
                let matched: Vec<&'static str> = tags.iter().copied().filter(|t| weight_of(t).is_some()).collect();
                let score: f32 = matched.iter().filter_map(|t| weight_of(t)).sum();
                (score > 0.0).then(|| TagMatch { node: node.clone(), score, matched, verse_tag_count: tags.len() })
            })
            .collect();
        matches.sort_by(|a, b| {
            b.score
                .total_cmp(&a.score)
                .then(a.verse_tag_count.cmp(&b.verse_tag_count))
                .then(a.node.node_id.cmp(&b.node.node_id))
        });
        matches
    }

    /// The node for Bhagavad Gita `chapter.verse`, if loaded.
    pub fn find_by_ref(&self, chapter: u32, verse: u32) -> Option<GhostNode> {
        self.nodes.read().values().find(|n| n.chapter == chapter && n.verse == verse).cloned()
    }
    pub fn get_healing_neighbors(&self, node_id: u32) -> Option<Vec<GhostNode>> {
        let nodes = self.nodes.read();
        let node = nodes.get(&node_id)?;
        let mut neighbors = Vec::new();
        for &neighbor_id in &node.neighbors {
            if let Some(neighbor_node) = nodes.get(&neighbor_id) {
                neighbors.push(neighbor_node.clone());
            }
        }
        Some(neighbors)
    }

    pub fn len(&self) -> usize { self.nodes.read().len() }
    pub fn is_empty(&self) -> bool { self.nodes.read().is_empty() }
}

impl Default for GhostBrain {
    fn default() -> Self { Self::new() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_load_real_ghost_dataset() {
        let path = Path::new("ghost_dataset.json");
        if path.exists() {
            let brain = GhostBrain::load_ghost_dataset(path).unwrap();
            assert!(brain.len() >= 700);
            let found = brain.find_by_keyword("I am afraid of dying");
            assert!(found.is_some());
            assert!(!found.unwrap().healing_message.is_empty());
        }
    }

    fn verses(list: &[(&str, u32, u32, &str)]) -> GhostBrain {
        let brain = GhostBrain::new();
        for (id, c, v, text) in list {
            brain.add_node(id.to_string(), *c, *v, text.to_string());
        }
        brain
    }

    const SAMPLE: &[(&str, u32, u32, &str)] = &[
        ("BG1.1", 1, 1, "1.1 The King Dhritarashtra asked: O Sanjaya! What happened on the sacred battlefield of Kurukshetra?"),
        ("BG2.14", 2, 14, "2.14 Those external relations which bring cold and heat, pain and happiness, they come and go."),
        ("BG2.20", 2, 20, "2.20 It was not born; It will never die. The Spirit dies not when the body is dead."),
        ("BG2.23", 2, 23, "2.23 Weapons cleave It not, fire burns It not, water drenches It not, and wind dries It not."),
        ("BG2.47", 2, 47, "2.47 But thou hast only the right to work, but none to the fruit thereof."),
        ("BG6.9", 6, 9, "6.9 He looks impartially on all - lover, friend or foe; indifferent or hostile; alien or relative."),
    ];

    #[test]
    fn bullied_scores_the_verse_with_the_most_matching_tags() {
        let brain = verses(SAMPLE);
        let ranked = brain.tag_scores("I was bullied at school");
        // 2.23 carries abuse and cruelty (1.0 + 1.0); 6.9 only isolation (0.7).
        assert_eq!(ranked[0].node.verse_id, "BG2.23");
        assert_eq!(ranked[0].matched, ["abuse", "cruelty"]);
        assert!((ranked[0].score - 2.0).abs() < 1e-6);
        assert_eq!(ranked[1].node.verse_id, "BG6.9");
        assert!(ranked.iter().all(|m| m.node.verse_id != "BG2.47"), "a work verse must not match bullying");
        assert_eq!(brain.find_by_keyword("I was bullied at school").unwrap().verse_id, "BG2.23");
    }

    #[test]
    fn the_brief_examples_find_their_verses() {
        let brain = verses(SAMPLE);
        assert_eq!(brain.find_by_keyword("I am so afraid of dying").unwrap().verse_id, "BG2.20");
        assert_eq!(brain.find_by_keyword("the pain and suffering never ends").unwrap().verse_id, "BG2.14");
        assert_eq!(brain.find_by_keyword("everyone excluded me").unwrap().verse_id, "BG6.9");
    }

    #[test]
    fn untagged_verses_and_tagless_queries_never_match() {
        let brain = verses(SAMPLE);
        assert!(brain.find_by_keyword("battlefield").is_none()); // a place, not a feeling
        assert!(brain.find_by_keyword("zzqx").is_none());
        assert!(brain.find_by_keyword("").is_none());
        assert!(brain.tag_scores("my grief").iter().all(|m| m.node.verse_id != "BG1.1"));
    }

    #[test]
    fn ties_go_to_the_more_focused_verse() {
        let brain = verses(&[
            ("BG2.48", 2, 48, "2.48 Look upon success and failure with an equal eye."),
            ("BG2.47", 2, 47, "2.47 But thou hast only the right to work, but none to the fruit thereof."),
        ]);
        // Both carry duty and results; 2.47 has three tags to 2.48's four.
        assert_eq!(brain.find_by_keyword("deadline pressure").unwrap().verse_id, "BG2.47");
        // "failed" adds success_failure, which only 2.48 carries.
        assert_eq!(brain.find_by_keyword("I failed my exam").unwrap().verse_id, "BG2.48");
    }

    #[test]
    fn real_dataset_answers_bullying_with_an_untouched_soul_verse() {
        let path = Path::new("ghost_dataset.json");
        if !path.exists() {
            return;
        }
        let brain = GhostBrain::load_ghost_dataset(path).unwrap();
        let untouched = ["BG2.19", "BG2.20", "BG2.23", "BG2.24", "BG6.7", "BG12.13", "BG12.19", "BG13.32", "BG14.24", "BG14.25", "BG6.9"];
        for query in ["I was bullied at school", "they mock and insult me every day", "my brother abuses me"] {
            let top = brain.find_by_keyword(query).unwrap();
            assert!(untouched.contains(&top.verse_id.as_str()), "{:?} -> {} {}", query, top.verse_id, top.healing_message);
        }
        assert_eq!(brain.find_by_keyword("I was bullied at school").unwrap().verse_id, "BG2.23");
    }

    #[test]
    fn test_ghost_brain_keyword_matching() {
        let brain = GhostBrain::new();
        brain.add_node("BG2.47".into(), 2, 47, "You have a right to perform your prescribed duty, but you are not entitled to the fruits of action.".into());
        let match_node = brain.find_by_keyword("prescribed duty");
        assert!(match_node.is_some());
        assert_eq!(match_node.unwrap().verse_id, "BG2.47");
    }
}
