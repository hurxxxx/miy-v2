//! Search of a catalogue by the words of a request. An empty answer makes a
//! developer or an agent build a second source for data that already exists,
//! so a request that no entry matches in full shows the closest entries.
use super::Resource;
use serde_json::{Value, json};
use std::collections::BTreeMap;

const PAGE_BYTES: usize = 512 * 1024;

/// Particles and endings after a Korean noun: "재고를", "창고에서는", "고객별".
const ENDINGS: &[&str] = &[
    "에서", "에게", "으로", "부터", "까지", "보다", "처럼", "마다", "하고", "한테", "께서", "이랑",
    "은", "는", "이", "가", "을", "를", "의", "에", "로", "와", "과", "도", "만", "나", "랑", "들",
    "별",
];

/// What to do with data. These words tell no entry from another.
const ACTIONS: &[&str] = &[
    "조회", "검색", "목록", "등록", "생성", "추가", "수정", "변경", "삭제", "search", "list",
    "get", "create", "update", "delete",
];

/// The part of a word that names something. What is left always begins the
/// word, so a text with the whole word has this part too.
fn stem(word: &str) -> &str {
    let mut word = word;
    while let Some(rest) = ENDINGS
        .iter()
        .find_map(|ending| word.strip_suffix(ending))
        .filter(|rest| rest.chars().count() >= 2)
    {
        word = rest;
    }
    word
}

fn words(query: &str) -> Vec<String> {
    let query = query.to_lowercase();
    let words = query.split_whitespace().map(|word| {
        let name = word.trim_matches(|c: char| !c.is_alphanumeric());
        stem(if name.is_empty() { word } else { name })
    });
    // "발주를 수정해줘" asks for orders. "수정" alone asks for that word.
    let (actions, names): (Vec<_>, Vec<_>) = words.partition(|word| {
        (ACTIONS.iter()).any(|a| word == a || (!a.is_ascii() && word.starts_with(a)))
    });
    let words = if names.is_empty() { actions } else { names };
    words.into_iter().map(str::to_owned).collect()
}

/// An entry's word that is a part of a longer one in the request: "발주" in
/// "발주서" or "긴급발주", "order" in "orders".
fn inside(word: &str, text: &str) -> bool {
    text.split(|c: char| !c.is_alphanumeric()).any(|known| {
        let known = stem(known);
        let enough = if known.is_ascii() { 4 } else { 2 };
        known.chars().count() >= enough && word.contains(known)
    })
}

/// What a request may name an entry by.
pub(super) struct Text {
    /// Its names and descriptions.
    pub names: String,
    /// Where nobody has described the data: whatever else mentions it.
    pub mentions: String,
}

impl Text {
    pub fn of<'a>(
        app: &str,
        key: &str,
        r: &Resource,
        operations: impl Iterator<Item = &'a str>,
    ) -> Self {
        let mut names = format!(
            "{app} {key} {} {} {}",
            r.title,
            r.description,
            r.aliases.join(" ")
        );
        for op in operations {
            names.extend([" ", op]);
            if let Some(action) = r.transitions.get(op) {
                names.extend([" ", &action.description]);
            }
        }
        Self {
            names,
            mentions: String::new(),
        }
    }
}

/// One page of the entries found. Only the page itself is held, so a second
/// reading of the candidates is needed to order partial matches.
pub(super) struct Page {
    words: Vec<String>,
    offset: usize,
    limit: usize,
    /// Entries read so far, by how well they match: two points for each word
    /// that names the entry and one for each that only comes close to it.
    seen: Vec<usize>,
    /// Where the entries with that many points begin in the list, if listed.
    begin: Vec<Option<usize>>,
    items: BTreeMap<usize, Value>,
}

impl Page {
    pub fn new(query: &str, offset: usize, limit: usize) -> Self {
        let words = words(query);
        let every = 2 * words.len();
        let mut begin = vec![None; every + 1];
        begin[every] = Some(0);
        Self {
            seen: vec![0; every + 1],
            words,
            offset,
            limit,
            begin,
            items: BTreeMap::new(),
        }
    }

    pub fn offer(&mut self, text: &Text, item: impl FnOnce() -> Value) {
        let (names, mentions) = (text.names.to_lowercase(), text.mentions.to_lowercase());
        // Spacing differs between people: "재고 관리" and "재고관리" are the same.
        let joined = names.split_whitespace().collect::<String>();
        let points = |word: &String| {
            if names.contains(word) || joined.contains(word) {
                2
            } else {
                usize::from(mentions.contains(word) || inside(word, &names))
            }
        };
        let points = self.words.iter().map(points).sum::<usize>();
        let nth = self.seen[points];
        self.seen[points] += 1;
        let Some(position) = self.begin[points].map(|begin| begin + nth) else {
            return;
        };
        if (self.offset..self.offset + self.limit).contains(&position) {
            self.items.insert(position, item());
        }
    }

    /// After all candidates: true if they must be offered once more, because
    /// none has every word and some have a part of them.
    pub fn again(&mut self) -> bool {
        let every = 2 * self.words.len();
        if self.begin[..every].iter().any(Option::is_some)
            || self.seen[every] > 0
            || self.seen.iter().skip(1).all(|n| *n == 0)
        {
            return false;
        }
        let mut position = 0;
        for points in (1..every).rev() {
            self.begin[points] = Some(position);
            position += self.seen[points];
        }
        self.seen.fill(0);
        true
    }

    pub fn finish(self) -> Value {
        let total: usize = (self.begin.iter().zip(&self.seen))
            .filter_map(|(begin, seen)| begin.map(|_| seen))
            .sum();
        let partial = self.begin[..2 * self.words.len()]
            .iter()
            .any(Option::is_some);
        let mut bytes = 0;
        let mut items = Vec::new();
        for item in self.items.into_values() {
            bytes += item.to_string().len();
            if bytes > PAGE_BYTES && !items.is_empty() {
                break;
            }
            items.push(item);
        }
        let next = self.offset + items.len();
        // "none" is no proof that the data is missing: it may have another name.
        let matched = match total {
            0 => "none",
            _ if partial => "some_words",
            _ => "every_word",
        };
        json!({"items":items,"total":total,"nextOffset":(next<total).then_some(next),"match":matched})
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn search(query: &str, offset: usize, limit: usize, texts: &[&str]) -> Value {
        let mut page = Page::new(query, offset, limit);
        loop {
            // Behind a bar: what only mentions the entry.
            for text in texts {
                let (names, mentions) = text.split_once('|').unwrap_or((text, ""));
                let (names, mentions) = (names.into(), mentions.into());
                page.offer(&Text { names, mentions }, || json!(text));
            }
            if !page.again() {
                return page.finish();
            }
        }
    }

    #[test]
    fn a_request_finds_the_same_entry_in_the_words_people_use() {
        let texts = ["부품 창고 parts 부품 재고 관리", "회의실 rooms 회의실 예약"];
        for query in [
            "부품",
            "부품을",
            "부품들의",
            "창고에서는",
            "재고관리",
            "재고 관리를",
            "PARTS의",
            "'부품', 재고?",
        ] {
            let found = search(query, 0, 10, &texts);
            assert_eq!(found["items"], json!([texts[0]]), "{query}");
            assert_eq!(found["match"], "every_word", "{query}");
            assert_eq!(found["total"], 1);
        }
        // A short word stays whole: "회의" is not "회" with a particle.
        assert_eq!(stem("회의"), "회의");
        assert_eq!(stem("평가"), "평가");
        assert_eq!(stem("사람들에게는"), "사람");
        assert_eq!(search("%", 0, 10, &texts)["total"], 0);
        assert_eq!(search("", 0, 10, &texts)["total"], 2);
        let nothing = search("없는말", 0, 10, &texts);
        assert_eq!(
            nothing,
            json!({"items":[],"total":0,"nextOffset":null,"match":"none"})
        );
    }

    #[test]
    fn a_request_finds_what_it_is_about_and_not_what_to_do() {
        let texts = [
            "구매 orders 발주 구매 발주와 납기 finish 발주를 마감합니다",
            "자재 stock 재고 창고별 재고",
            "업무판|list_projects /projects 프로젝트 목록 조회",
            "게시판|list_posts /posts 게시글 목록 조회",
        ];
        for (query, expected, matched) in [
            // The contract says "발주". A person asks for the document, for a
            // kind of it or for something to be done with it.
            ("발주서", 0, "some_words"),
            ("긴급발주", 0, "some_words"),
            ("발주 수정", 0, "every_word"),
            ("발주를 수정해줘", 0, "every_word"),
            ("발주 마감", 0, "every_word"),
            ("update order", 0, "every_word"),
            ("재고현황", 1, "some_words"),
            ("재고 목록", 1, "every_word"),
            // An app without a model is known by what its API mentions.
            ("프로젝트", 2, "some_words"),
            ("프로젝트 등록", 2, "some_words"),
            ("게시판", 3, "every_word"),
        ] {
            let found = search(query, 0, 10, &texts);
            assert_eq!(found["items"], json!([texts[expected]]), "{query}");
            assert_eq!(found["match"], matched, "{query}");
        }
        // An action finds nothing by itself while the data has no match.
        for query in ["급여 조회", "급여 목록을 보여줘", "reorder"] {
            assert_eq!(search(query, 0, 10, &texts)["match"], "none", "{query}");
        }
        // Without another word the action itself is the request.
        assert_eq!(search("목록", 0, 10, &texts)["total"], 2);
        // Named data comes before an app that only mentions it.
        let texts = ["업무판|재고 메모", "자재 재고", "비품 재고 대장"];
        let found = search("재고 실사", 0, 10, &texts);
        assert_eq!(found["items"], json!([texts[1], texts[2], texts[0]]));
        assert_eq!(found["match"], "some_words");
    }

    #[test]
    fn a_full_match_stands_alone_and_otherwise_the_closest_come_first() {
        let texts = ["b", "a", "a b", "c", "b a d", "c b"];
        let full = search("a b", 0, 10, &texts);
        assert_eq!(full["items"], json!(["a b", "b a d"]));
        let near = search("a x b", 0, 10, &texts);
        assert_eq!(near["match"], "some_words");
        assert_eq!(near["total"], 5);
        assert_eq!(near["items"], json!(["a b", "b a d", "b", "a", "c b"]));
        // Pages of partial matches join without a gap or a repeat.
        let mut joined = Vec::new();
        let mut offset = Some(0);
        while let Some(at) = offset {
            let page = search("a x b", at as usize, 2, &texts);
            joined.extend(page["items"].as_array().unwrap().clone());
            offset = page["nextOffset"].as_u64();
        }
        assert_eq!(json!(joined), near["items"]);
    }

    #[test]
    fn a_page_is_bounded_and_the_next_one_continues() {
        let large = "a".repeat(PAGE_BYTES / 2);
        let texts = [large.as_str(); 3];
        let mut offset = Some(0);
        let mut pages = 0;
        while let Some(at) = offset {
            let page = search("a", at as usize, 200, &texts);
            assert!(page.to_string().len() < PAGE_BYTES + 200);
            offset = page["nextOffset"].as_u64();
            pages += 1;
        }
        assert_eq!(pages, 3);
    }
}
