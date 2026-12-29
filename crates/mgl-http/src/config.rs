use crate::sort::Category;
use serde::{Deserialize, Serialize};
const DEFAULT_FOLDER_NAMES: [&str; 7] = [
    "Videos",
    "Music",
    "Documents",
    "Archives",
    "Apps",
    "Images",
    "Other",
];

/// Cleans one folder name segment using the same rules as `subfolderName`: strips control chars,
/// path separators and reserved characters, removes `..`, drops leading dots, caps at 64 chars
/// and 200 UTF-8 bytes (cutting only between grapheme clusters) so multi-byte emoji stay well below
/// Android/Linux filename byte limits.
pub fn clean_folder_name(input: &str) -> String {
    let mut cleaned: String = input
        .chars()
        .filter(|&c| {
            let u = c as u32;
            u >= 0x20
                && u != 0x7f
                && !matches!(c, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
        })
        .collect();
    while cleaned.contains("..") {
        cleaned = cleaned.replace("..", "");
    }
    let collapsed: String = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    let trimmed = collapsed.trim().trim_start_matches('.').trim();
    let capped = cap_on_clusters(trimmed, 64, 200);
    capped.trim_end_matches(['.', ' ']).to_string()
}

/// True for a code point that continues the cluster before it: a zero width joiner, a variation
/// selector, an emoji skin tone, a tag character or a combining mark.
fn extends_cluster(c: char) -> bool {
    matches!(
        c as u32,
        0x0300..=0x036F
            | 0x1AB0..=0x1AFF
            | 0x1DC0..=0x1DFF
            | 0x200D
            | 0x20D0..=0x20FF
            | 0xFE00..=0xFE0F
            | 0xFE20..=0xFE2F
            | 0x1F3FB..=0x1F3FF
            | 0xE0020..=0xE007F
            | 0xE0100..=0xE01EF
    )
}

fn is_regional_indicator(c: char) -> bool {
    matches!(c as u32, 0x1F1E6..=0x1F1FF)
}

/// Keeps whole clusters while the text stays within `max_chars` code points and `max_bytes` UTF-8
/// bytes. A cluster is a base code point with its joiner chains, selectors, marks and skin tones,
/// and a flag is its two regional indicators, so the cut never splits one. The same rule is in
/// `cleanSortFolderName`; keep the two in step.
fn cap_on_clusters(text: &str, max_chars: usize, max_bytes: usize) -> String {
    let cps: Vec<char> = text.chars().collect();
    let mut out = String::new();
    let mut chars = 0usize;
    let mut i = 0usize;
    while i < cps.len() {
        let start = i;
        i += 1;
        if is_regional_indicator(cps[start]) && i < cps.len() && is_regional_indicator(cps[i]) {
            i += 1;
        }
        while i < cps.len() && extends_cluster(cps[i]) {
            let joiner = cps[i] as u32 == 0x200D;
            i += 1;
            if joiner && i < cps.len() {
                i += 1;
            }
        }
        let cluster = &cps[start..i];
        let bytes: usize = cluster.iter().map(|c| c.len_utf8()).sum();
        if chars + cluster.len() > max_chars || out.len() + bytes > max_bytes {
            break;
        }
        out.extend(cluster.iter());
        chars += cluster.len();
    }
    out
}

/// Configured destination folder names for each of the seven fixed file categories.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SortByTypeFolders {
    pub videos: String,
    pub music: String,
    pub documents: String,
    pub archives: String,
    pub apps: String,
    pub images: String,
    pub other: String,
}

impl Default for SortByTypeFolders {
    fn default() -> Self {
        Self {
            videos: DEFAULT_FOLDER_NAMES[0].to_string(),
            music: DEFAULT_FOLDER_NAMES[1].to_string(),
            documents: DEFAULT_FOLDER_NAMES[2].to_string(),
            archives: DEFAULT_FOLDER_NAMES[3].to_string(),
            apps: DEFAULT_FOLDER_NAMES[4].to_string(),
            images: DEFAULT_FOLDER_NAMES[5].to_string(),
            other: DEFAULT_FOLDER_NAMES[6].to_string(),
        }
    }
}

impl SortByTypeFolders {
    pub fn folder_for(&self, cat: Category) -> &str {
        match cat {
            Category::Videos => &self.videos,
            Category::Music => &self.music,
            Category::Documents => &self.documents,
            Category::Archives => &self.archives,
            Category::Apps => &self.apps,
            Category::Images => &self.images,
            Category::Other => &self.other,
        }
    }

    /// All seven names, in the order of the categories.
    pub fn names(&self) -> [&str; 7] {
        [
            &self.videos,
            &self.music,
            &self.documents,
            &self.archives,
            &self.apps,
            &self.images,
            &self.other,
        ]
    }

    /// Cleans all seven names and enforces case-insensitive uniqueness, resetting any invalid,
    /// empty or colliding name to its default so two categories can never share a folder.
    pub fn sanitize(&mut self) {
        let mut vals: [String; 7] = [
            clean_folder_name(&self.videos),
            clean_folder_name(&self.music),
            clean_folder_name(&self.documents),
            clean_folder_name(&self.archives),
            clean_folder_name(&self.apps),
            clean_folder_name(&self.images),
            clean_folder_name(&self.other),
        ];
        let mut reset = [false; 7];
        for i in 0..7 {
            let empty = vals[i].is_empty();
            let dup = (0..i).any(|j| !reset[j] && vals[j].eq_ignore_ascii_case(&vals[i]));
            if empty || dup {
                reset[i] = true;
                vals[i] = DEFAULT_FOLDER_NAMES[i].to_string();
            }
        }
        // If a kept custom name equals the default of a category we just reset (for example
        // `videos: ""` with `other: "Videos"`), reset that custom entry too so uniqueness holds.
        loop {
            let mut changed = false;
            for i in 0..7 {
                if reset[i] {
                    continue;
                }
                if (0..7).any(|j| j != i && reset[j] && vals[i].eq_ignore_ascii_case(&vals[j])) {
                    reset[i] = true;
                    vals[i] = DEFAULT_FOLDER_NAMES[i].to_string();
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        let [videos, music, documents, archives, apps, images, other] = vals;
        self.videos = videos;
        self.music = music;
        self.documents = documents;
        self.archives = archives;
        self.apps = apps;
        self.images = images;
        self.other = other;
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct SortByTypeConfig {
    pub enabled: bool,
    pub folders: SortByTypeFolders,
}
