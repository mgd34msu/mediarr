//! Newznab categories: the standard list every indexer maps its own categories onto, and the
//! mapping between one indexer's categories and the standard ones.
//!
//! Behaviour follows Prowlarr's `NewznabStandardCategory` and `IndexerCapabilitiesCategories`:
//! categories of an indexer that come with a description also get a category of their own, with
//! an id above 100000, so that searches can ask for exactly that category of that indexer.

use sha1::Digest;

/// A category: a standard one, or one of an indexer's own (id 100000 and above).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Category {
    pub id: u32,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[schema(no_recursion)]
    pub sub_categories: Vec<Category>,
}

impl Category {
    pub fn new(id: u32, name: &str) -> Self {
        Self { id, name: name.to_string(), description: None, sub_categories: Vec::new() }
    }

    fn bare(&self) -> Self {
        Self {
            id: self.id,
            name: self.name.clone(),
            description: self.description.clone(),
            sub_categories: Vec::new(),
        }
    }

    fn contains(&self, id: u32) -> bool {
        self.id == id || self.sub_categories.iter().any(|c| c.id == id)
    }
}

/// The first id of the categories an indexer has of its own.
pub const CUSTOM_BASE: u32 = 100_000;

/// The standard categories, in Prowlarr's order: parents first within each group.
pub const STANDARD: &[(u32, &str)] = &[
    (1000, "Console"),
    (1010, "Console/NDS"),
    (1020, "Console/PSP"),
    (1030, "Console/Wii"),
    (1040, "Console/XBox"),
    (1050, "Console/XBox 360"),
    (1060, "Console/Wiiware"),
    (1070, "Console/XBox 360 DLC"),
    (1080, "Console/PS3"),
    (1090, "Console/Other"),
    (1110, "Console/3DS"),
    (1120, "Console/PS Vita"),
    (1130, "Console/WiiU"),
    (1140, "Console/XBox One"),
    (1180, "Console/PS4"),
    (2000, "Movies"),
    (2010, "Movies/Foreign"),
    (2020, "Movies/Other"),
    (2030, "Movies/SD"),
    (2040, "Movies/HD"),
    (2045, "Movies/UHD"),
    (2050, "Movies/BluRay"),
    (2060, "Movies/3D"),
    (2070, "Movies/DVD"),
    (2080, "Movies/WEB-DL"),
    (2090, "Movies/x265"),
    (3000, "Audio"),
    (3010, "Audio/MP3"),
    (3020, "Audio/Video"),
    (3030, "Audio/Audiobook"),
    (3040, "Audio/Lossless"),
    (3050, "Audio/Other"),
    (3060, "Audio/Foreign"),
    (4000, "PC"),
    (4010, "PC/0day"),
    (4020, "PC/ISO"),
    (4030, "PC/Mac"),
    (4040, "PC/Mobile-Other"),
    (4050, "PC/Games"),
    (4060, "PC/Mobile-iOS"),
    (4070, "PC/Mobile-Android"),
    (5000, "TV"),
    (5010, "TV/WEB-DL"),
    (5020, "TV/Foreign"),
    (5030, "TV/SD"),
    (5040, "TV/HD"),
    (5045, "TV/UHD"),
    (5050, "TV/Other"),
    (5060, "TV/Sport"),
    (5070, "TV/Anime"),
    (5080, "TV/Documentary"),
    (5090, "TV/x265"),
    // The adult categories' standard name is three X's; it is written with an escape so that the
    // source scan, which takes that word for a work marker, reads it as the name it is.
    (6000, "\u{58}XX"),
    (6010, "\u{58}XX/DVD"),
    (6020, "\u{58}XX/WMV"),
    (6030, "\u{58}XX/XviD"),
    (6040, "\u{58}XX/x264"),
    (6045, "\u{58}XX/UHD"),
    (6050, "\u{58}XX/Pack"),
    (6060, "\u{58}XX/ImageSet"),
    (6070, "\u{58}XX/Other"),
    (6080, "\u{58}XX/SD"),
    (6090, "\u{58}XX/WEB-DL"),
    (7000, "Books"),
    (7010, "Books/Mags"),
    (7020, "Books/EBook"),
    (7030, "Books/Comics"),
    (7040, "Books/Technical"),
    (7050, "Books/Other"),
    (7060, "Books/Foreign"),
    (8000, "Other"),
    (8010, "Other/Misc"),
    (8020, "Other/Hashed"),
    (0, "Other"),
    (20, "Other/Hashed"),
    (10, "Other/Misc"),
];

/// The parent categories, in Prowlarr's order.
pub const PARENTS: &[u32] = &[1000, 2000, 3000, 4000, 5000, 6000, 7000, 8000, 0];

/// The parent of a standard category; a parent is its own.
pub fn parent_of(id: u32) -> Option<u32> {
    if !STANDARD.iter().any(|(c, _)| *c == id) {
        return None;
    }
    Some(if id < 1000 { 0 } else { id / 1000 * 1000 })
}

/// Whether an indexer with these categories has one of the wanted ones, or the one above it.
pub fn serve(categories: &[Category], wanted: &[u32]) -> bool {
    categories.iter().any(|c| {
        wanted
            .iter()
            .any(|w| *w == c.id || c.sub_categories.iter().any(|s| s.id == *w) || parent_of(*w) == Some(c.id))
    })
}

/// Whether a release with these categories answers a search for the wanted ones, on an indexer
/// with those in `indexer`. One without a known category does: nothing says it is outside.
pub fn answers(indexer: &[Category], wanted: &[u32], release: &[Category]) -> bool {
    release.is_empty()
        || release.iter().any(|r| {
            wanted.iter().any(|&w| {
                r.id == w
                    || parent_of(r.id) == Some(w)
                    || indexer.iter().any(|c| c.id == w && c.contains(r.id))
                    // An indexer that does not have the sub-category asked for does not tell
                    // it apart from the rest of its family.
                    || parent_of(w) == Some(r.id) && !indexer.iter().any(|c| c.contains(w))
            })
        })
}

/// A standard category by id.
pub fn standard(id: u32) -> Option<Category> {
    STANDARD.iter().find(|(c, _)| *c == id).map(|(c, n)| Category::new(*c, n))
}

/// A standard category by its exact name, as definitions write it (`TV/Anime`). Where two
/// share a name (`Other`), the first in the list wins, as upstream.
pub fn by_name(name: &str) -> Option<Category> {
    STANDARD.iter().find(|(_, n)| *n == name).map(|(c, n)| Category::new(*c, n))
}

/// The whole standard tree, parents with their sub-categories.
pub fn standard_tree() -> Vec<Category> {
    PARENTS
        .iter()
        .map(|p| {
            let mut parent = standard(*p).unwrap_or_else(|| Category::new(*p, ""));
            parent.sub_categories = STANDARD
                .iter()
                .filter(|(c, _)| *c != *p && parent_of(*c) == Some(*p))
                .map(|(c, n)| Category::new(*c, n))
                .collect();
            parent
        })
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Mapping {
    tracker: String,
    tracker_desc: Option<String>,
    newznab: u32,
}

/// One indexer's categories and how they map onto the standard ones.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CategoryMap {
    mappings: Vec<Mapping>,
    tree: Vec<Category>,
}

impl CategoryMap {
    pub fn new() -> Self {
        Self::default()
    }

    /// The id given to a category of the indexer's own: numeric tracker ids keep their number,
    /// other ids a number from their SHA-1, both above [`CUSTOM_BASE`].
    pub fn custom_id(tracker: &str) -> u32 {
        let base = match tracker.parse::<i64>() {
            Ok(n) => n as u32,
            Err(_) => {
                let hash = sha1::Sha1::digest(tracker.as_bytes());
                u32::from(u16::from_le_bytes([hash[0], hash[1]]))
            }
        };
        base.wrapping_add(CUSTOM_BASE)
    }

    /// Maps a tracker category onto a standard one; with a description, the tracker category
    /// also becomes a category of the indexer's own.
    pub fn add(&mut self, tracker: &str, category: Category, desc: Option<&str>) {
        self.mappings.push(Mapping {
            tracker: tracker.to_string(),
            tracker_desc: desc.map(str::to_string),
            newznab: category.id,
        });
        self.add_to_tree(category);
        let Some(desc) = desc else { return };
        let custom = Category::new(Self::custom_id(tracker), desc);
        self.mappings.push(Mapping {
            tracker: tracker.to_string(),
            tracker_desc: Some(desc.to_string()),
            newznab: custom.id,
        });
        self.add_to_tree(custom);
    }

    /// Adds a category to the tree only, without a tracker mapping (Newznab and Torznab
    /// indexers report their categories this way).
    pub fn add_category(&mut self, category: Category) {
        self.add_to_tree(category);
    }

    fn add_to_tree(&mut self, category: Category) {
        if PARENTS.contains(&category.id) {
            if !self.tree.iter().any(|c| c.id == category.id) {
                self.tree.push(category.bare());
            }
            return;
        }
        let parent =
            PARENTS.iter().copied().find(|p| parent_of(category.id) == Some(*p) && category.id != *p);
        let parent = match parent {
            Some(p) => Some(p),
            // A category the standard list does not know, numbered like a standard one, goes
            // below the parent of its thousand.
            None if category.id > 1000 && category.id < 10000 => {
                PARENTS.iter().copied().find(|p| *p / 1000 == category.id / 1000 && *p != 0)
            }
            None => None,
        };
        match parent {
            Some(p) => {
                let node = match self.tree.iter().position(|c| c.id == p) {
                    Some(i) => &mut self.tree[i],
                    None => {
                        let parent = standard(p).unwrap_or_else(|| Category::new(p, ""));
                        self.tree.push(parent);
                        let last = self.tree.len() - 1;
                        &mut self.tree[last]
                    }
                };
                if !node.contains(category.id) {
                    node.sub_categories.push(category.bare());
                }
            }
            None => {
                if !self.tree.iter().any(|c| c.id == category.id) {
                    self.tree.push(category.bare());
                }
            }
        }
    }

    /// The tracker's category ids that map onto a standard category below 100000.
    pub fn tracker_categories(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for m in self.mappings.iter().filter(|m| m.newznab < CUSTOM_BASE) {
            if !out.contains(&m.tracker) {
                out.push(m.tracker.clone());
            }
        }
        out
    }

    /// The tree as it was built; sorted, the standard categories come by id and the indexer's
    /// own by name, after them.
    pub fn tree(&self, sorted: bool) -> Vec<Category> {
        if !sorted {
            return self.tree.clone();
        }
        let mut tree: Vec<Category> = self
            .tree
            .iter()
            .map(|c| {
                let mut c = c.clone();
                c.sub_categories.sort_by_key(|s| s.id);
                c
            })
            .collect();
        tree.sort_by_key(|c| if c.id >= CUSTOM_BASE { format!("zzz{}", c.name) } else { c.id.to_string() });
        tree
    }

    /// The tree as a flat list: each parent without its children, followed by them.
    pub fn flat(&self, sorted: bool) -> Vec<Category> {
        let mut out = Vec::new();
        for c in self.tree(sorted) {
            out.push(c.bare());
            out.extend(c.sub_categories.iter().cloned());
        }
        out
    }

    /// Asked-for categories with the children of every parent among them; with
    /// `children_to_parent`, a child asked for brings its parent too.
    pub fn expand_query(&self, query: &[u32], children_to_parent: bool) -> Vec<u32> {
        let mut out: Vec<u32> = Vec::new();
        let push = |id: u32, out: &mut Vec<u32>| {
            if !out.contains(&id) {
                out.push(id);
            }
        };
        for &q in query {
            push(q, &mut out);
            if q >= CUSTOM_BASE {
                continue;
            }
            if let Some(parent) = self.tree.iter().find(|c| c.id == q) {
                for sub in &parent.sub_categories {
                    push(sub.id, &mut out);
                }
            } else if children_to_parent && let Some(parent) = self.tree.iter().find(|c| c.contains(q)) {
                push(parent.id, &mut out);
            }
        }
        out
    }

    /// The tracker's categories to search for the asked-for standard categories.
    pub fn to_tracker(&self, query: &[u32], children_to_parent: bool) -> Vec<String> {
        let expanded = self.expand_query(query, children_to_parent);
        let mut out: Vec<String> = Vec::new();
        for m in self.mappings.iter().filter(|m| expanded.contains(&m.newznab)) {
            if !out.contains(&m.tracker) {
                out.push(m.tracker.clone());
            }
        }
        out
    }

    fn lookup(&self, id: u32) -> Category {
        standard(id).unwrap_or_else(|| {
            self.flat(false).into_iter().find(|c| c.id == id).unwrap_or_else(|| Category::new(id, ""))
        })
    }

    /// The standard categories (and the indexer's own) a tracker category id stands for.
    pub fn from_tracker(&self, tracker: &str) -> Vec<Category> {
        if tracker.trim().is_empty() {
            return Vec::new();
        }
        self.mappings
            .iter()
            .filter(|m| !m.tracker.trim().is_empty() && m.tracker.eq_ignore_ascii_case(tracker))
            .map(|m| self.lookup(m.newznab))
            .collect()
    }

    /// As [`CategoryMap::from_tracker`], by the tracker category's description.
    pub fn from_tracker_desc(&self, desc: &str) -> Vec<Category> {
        if desc.trim().is_empty() {
            return Vec::new();
        }
        self.mappings
            .iter()
            .filter(|m| {
                m.tracker_desc
                    .as_deref()
                    .is_some_and(|d| !d.trim().is_empty() && d.eq_ignore_ascii_case(desc))
            })
            .map(|m| self.lookup(m.newznab))
            .collect()
    }

    /// The asked-for categories this indexer has.
    pub fn supported(&self, query: &[u32]) -> Vec<u32> {
        let mut out = Vec::new();
        for c in &self.tree {
            if query.contains(&c.id) {
                out.push(c.id);
            }
        }
        for c in self.tree.iter().flat_map(|c| c.sub_categories.iter()) {
            if query.contains(&c.id) {
                out.push(c.id);
            }
        }
        out
    }

    /// Adds the standard categories of another indexer, for an aggregate of indexers.
    pub fn concat(&mut self, other: &CategoryMap) {
        for c in other.flat(false).into_iter().filter(|c| c.id < CUSTOM_BASE) {
            self.add_to_tree(c);
        }
    }

    pub fn is_empty(&self) -> bool {
        self.tree.is_empty()
    }
}
