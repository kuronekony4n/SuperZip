//! Markdown → a small block model the preview pane draws.
//!
//! Parsing happens on the preview worker thread, so the model holds no
//! colours or fonts; `ui::markdown` turns it into text layouts each frame.

use pulldown_cmark::{Alignment, CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};

/// Inline style bits for a [`Span`].
pub const STRONG: u8 = 1;
pub const EM: u8 = 2;
pub const CODE: u8 = 4;
pub const STRIKE: u8 = 8;
/// Placeholder text for an image (its alt text).
pub const IMAGE: u8 = 16;

/// A run of text with one style and, optionally, a link target.
#[derive(Clone, Debug, PartialEq)]
pub struct Span {
    pub text: String,
    pub style: u8,
    pub link: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Marker {
    Bullet,
    Number(u64),
    Task(bool),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Align {
    Left,
    Center,
    Right,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Body {
    Heading(u8, Vec<Span>),
    Para(Vec<Span>),
    Code { lang: String, text: String },
    Rule,
    Table {
        align: Vec<Align>,
        head: Vec<Vec<Span>>,
        rows: Vec<Vec<Vec<Span>>>,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    pub body: Body,
    /// List nesting (0 = not in a list).
    pub depth: u8,
    /// Block-quote nesting.
    pub quote: u8,
    /// Set on the first block of a list item.
    pub marker: Option<Marker>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Doc {
    pub blocks: Vec<Block>,
}

/// File extensions rendered as Markdown.
pub fn is_markdown(ext: &str) -> bool {
    matches!(ext, "md" | "markdown" | "mdown" | "mkd" | "mkdn")
}

#[derive(Default)]
struct TableBuild {
    align: Vec<Align>,
    head: Vec<Vec<Span>>,
    rows: Vec<Vec<Vec<Span>>>,
    row: Vec<Vec<Span>>,
}

#[derive(Default)]
struct State {
    blocks: Vec<Block>,
    inline: Option<Vec<Span>>,
    heading: Option<u8>,
    strong: u32,
    em: u32,
    strike: u32,
    links: Vec<String>,
    image: Option<usize>,
    code: Option<(String, String)>,
    html: Option<String>,
    lists: Vec<Option<u64>>,
    marker: Option<Marker>,
    quote: u8,
    table: Option<TableBuild>,
}

impl State {
    fn style(&self) -> u8 {
        let mut s = 0;
        if self.strong > 0 {
            s |= STRONG;
        }
        if self.em > 0 {
            s |= EM;
        }
        if self.strike > 0 {
            s |= STRIKE;
        }
        if self.image.is_some() {
            s |= IMAGE;
        }
        s
    }

    fn push_span(&mut self, text: &str, style: u8, link: Option<String>) {
        if text.is_empty() {
            return;
        }
        let spans = self.inline.get_or_insert_with(Vec::new);
        if let Some(last) = spans.last_mut() {
            if last.style == style && last.link == link {
                last.text.push_str(text);
                return;
            }
        }
        spans.push(Span {
            text: text.to_string(),
            style,
            link,
        });
    }

    /// Text, with bare URLs turned into links unless already inside one.
    fn push_text(&mut self, text: &str, extra: u8) {
        let style = self.style() | extra;
        if let Some(link) = self.links.last().cloned() {
            self.push_span(text, style, Some(link));
            return;
        }
        if extra & CODE != 0 {
            self.push_span(text, style, None);
            return;
        }
        let mut at = 0;
        for r in crate::preview::find_links(text) {
            self.push_span(&text[at..r.start], style, None);
            self.push_span(&text[r.clone()], style, Some(text[r.clone()].to_string()));
            at = r.end;
        }
        self.push_span(&text[at..], style, None);
    }

    fn push_block(&mut self, body: Body) {
        let depth = self.lists.len().min(u8::MAX as usize) as u8;
        self.blocks.push(Block {
            body,
            depth,
            quote: self.quote,
            marker: self.marker.take(),
        });
    }

    /// Close the running paragraph (also catches loose text in tight lists).
    fn flush(&mut self) {
        if self.table.is_some() {
            return;
        }
        if let Some(spans) = self.inline.take() {
            let spans = trim_spans(spans);
            if !spans.is_empty() {
                match self.heading {
                    Some(level) => self.push_block(Body::Heading(level, spans)),
                    None => self.push_block(Body::Para(spans)),
                }
            }
        }
    }
}

/// Drop trailing line breaks and leading whitespace.
fn trim_spans(mut spans: Vec<Span>) -> Vec<Span> {
    while let Some(last) = spans.last_mut() {
        let t = last.text.trim_end_matches(['\n', ' ']).len();
        last.text.truncate(t);
        if last.text.is_empty() {
            spans.pop();
        } else {
            break;
        }
    }
    while let Some(first) = spans.first_mut() {
        let t = first.text.trim_start();
        if t.is_empty() {
            spans.remove(0);
        } else {
            first.text = t.to_string();
            break;
        }
    }
    spans
}

fn heading_level(l: HeadingLevel) -> u8 {
    match l {
        HeadingLevel::H1 => 1,
        HeadingLevel::H2 => 2,
        HeadingLevel::H3 => 3,
        HeadingLevel::H4 => 4,
        HeadingLevel::H5 => 5,
        HeadingLevel::H6 => 6,
    }
}

/// Very small HTML-to-text pass for raw HTML blocks: line breaks for `<br>`
/// and block tags, everything else stripped.
fn html_to_text(html: &str) -> String {
    let mut out = String::new();
    let mut rest = html;
    while let Some(lt) = rest.find('<') {
        out.push_str(&rest[..lt]);
        let Some(gt) = rest[lt..].find('>') else {
            rest = &rest[lt..];
            break;
        };
        let tag = rest[lt + 1..lt + gt].trim_start_matches('/').to_ascii_lowercase();
        let name: String = tag.chars().take_while(|c| c.is_ascii_alphanumeric()).collect();
        if matches!(name.as_str(), "br" | "p" | "div" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "li" | "tr") {
            out.push('\n');
        }
        rest = &rest[lt + gt + 1..];
    }
    out.push_str(rest);
    out.replace("&nbsp;", " ")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&")
}

pub fn parse(src: &str) -> Doc {
    let opts = Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    let mut s = State::default();
    for ev in Parser::new_ext(src, opts) {
        match ev {
            Event::Start(tag) => match tag {
                Tag::Paragraph => {
                    s.flush();
                    if s.table.is_none() {
                        s.inline = Some(Vec::new());
                    }
                }
                Tag::Heading { level, .. } => {
                    s.flush();
                    s.heading = Some(heading_level(level));
                    s.inline = Some(Vec::new());
                }
                Tag::BlockQuote(_) => {
                    s.flush();
                    s.quote = s.quote.saturating_add(1);
                }
                Tag::CodeBlock(kind) => {
                    s.flush();
                    let lang = match kind {
                        CodeBlockKind::Fenced(l) => l.split_whitespace().next().unwrap_or("").to_string(),
                        CodeBlockKind::Indented => String::new(),
                    };
                    s.code = Some((lang, String::new()));
                }
                Tag::HtmlBlock => {
                    s.flush();
                    s.html = Some(String::new());
                }
                Tag::List(start) => {
                    s.flush();
                    s.lists.push(start);
                }
                Tag::Item => {
                    s.flush();
                    let marker = match s.lists.last_mut() {
                        Some(Some(n)) => {
                            let m = Marker::Number(*n);
                            *n += 1;
                            m
                        }
                        _ => Marker::Bullet,
                    };
                    s.marker = Some(marker);
                }
                Tag::Emphasis => s.em += 1,
                Tag::Strong => s.strong += 1,
                Tag::Strikethrough => s.strike += 1,
                Tag::Link { dest_url, .. } => s.links.push(dest_url.to_string()),
                Tag::Image { dest_url, .. } => {
                    s.links.push(dest_url.to_string());
                    let len = s.inline.as_ref().map(|v| v.len()).unwrap_or(0);
                    s.image = Some(len);
                }
                Tag::Table(aligns) => {
                    s.flush();
                    s.table = Some(TableBuild {
                        align: aligns
                            .iter()
                            .map(|a| match a {
                                Alignment::Center => Align::Center,
                                Alignment::Right => Align::Right,
                                _ => Align::Left,
                            })
                            .collect(),
                        ..Default::default()
                    });
                }
                Tag::TableHead | Tag::TableRow => {
                    if let Some(t) = s.table.as_mut() {
                        t.row.clear();
                    }
                }
                Tag::TableCell => s.inline = Some(Vec::new()),
                _ => {}
            },
            Event::End(tag) => match tag {
                TagEnd::Paragraph => s.flush(),
                TagEnd::Heading(_) => {
                    s.flush();
                    s.heading = None;
                }
                TagEnd::BlockQuote(_) => {
                    s.flush();
                    s.quote = s.quote.saturating_sub(1);
                }
                TagEnd::CodeBlock => {
                    if let Some((lang, mut text)) = s.code.take() {
                        while text.ends_with('\n') {
                            text.pop();
                        }
                        s.push_block(Body::Code { lang, text });
                    }
                }
                TagEnd::HtmlBlock => {
                    if let Some(html) = s.html.take() {
                        for line in html_to_text(&html).lines() {
                            let line = line.trim();
                            if !line.is_empty() {
                                s.push_text(line, 0);
                                s.flush();
                            }
                        }
                    }
                }
                TagEnd::List(_) => {
                    s.flush();
                    s.lists.pop();
                }
                TagEnd::Item => {
                    s.flush();
                    if s.marker.is_some() {
                        // Empty item: still show its bullet.
                        s.push_block(Body::Para(Vec::new()));
                    }
                }
                TagEnd::Emphasis => s.em = s.em.saturating_sub(1),
                TagEnd::Strong => s.strong = s.strong.saturating_sub(1),
                TagEnd::Strikethrough => s.strike = s.strike.saturating_sub(1),
                TagEnd::Link => {
                    s.links.pop();
                }
                TagEnd::Image => {
                    let before = s.image.take().unwrap_or(0);
                    let len = s.inline.as_ref().map(|v| v.len()).unwrap_or(0);
                    if len <= before {
                        // No alt text: name it after the file.
                        let name = s.links.last().map(|l| l.rsplit('/').next().unwrap_or(l).to_string());
                        s.image = Some(before);
                        s.push_text(&name.unwrap_or_else(|| "image".into()), 0);
                        s.image = None;
                    }
                    s.links.pop();
                }
                TagEnd::TableCell => {
                    let spans = trim_spans(s.inline.take().unwrap_or_default());
                    if let Some(t) = s.table.as_mut() {
                        t.row.push(spans);
                    }
                }
                TagEnd::TableHead => {
                    if let Some(t) = s.table.as_mut() {
                        t.head = std::mem::take(&mut t.row);
                    }
                }
                TagEnd::TableRow => {
                    if let Some(t) = s.table.as_mut() {
                        let row = std::mem::take(&mut t.row);
                        t.rows.push(row);
                    }
                }
                TagEnd::Table => {
                    if let Some(t) = s.table.take() {
                        s.push_block(Body::Table {
                            align: t.align,
                            head: t.head,
                            rows: t.rows,
                        });
                    }
                }
                _ => {}
            },
            Event::Text(t) => {
                if let Some((_, code)) = s.code.as_mut() {
                    code.push_str(&t);
                } else {
                    s.push_text(&t, 0);
                }
            }
            Event::Code(t) => s.push_text(&t, CODE),
            Event::Html(h) => {
                if let Some(buf) = s.html.as_mut() {
                    buf.push_str(&h);
                }
            }
            Event::InlineHtml(h) => {
                let tag = h.trim_start_matches('<').trim_start_matches('/').to_ascii_lowercase();
                if tag.starts_with("br") {
                    s.push_text("\n", 0);
                }
            }
            Event::SoftBreak => s.push_text(" ", 0),
            Event::HardBreak => s.push_text("\n", 0),
            Event::Rule => {
                s.flush();
                s.push_block(Body::Rule);
            }
            Event::TaskListMarker(done) => {
                if s.marker == Some(Marker::Bullet) {
                    s.marker = Some(Marker::Task(done));
                }
            }
            _ => {}
        }
    }
    s.flush();
    Doc { blocks: s.blocks }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(spans: &[Span]) -> String {
        spans.iter().map(|s| s.text.as_str()).collect()
    }

    #[test]
    fn headings_paragraphs_and_inline() {
        let d = parse("# Title\n\nSome **bold** and `code` with [a link](https://x.org).\n");
        assert_eq!(d.blocks.len(), 2);
        let Body::Heading(1, h) = &d.blocks[0].body else { panic!() };
        assert_eq!(text(h), "Title");
        let Body::Para(p) = &d.blocks[1].body else { panic!() };
        assert_eq!(text(p), "Some bold and code with a link.");
        assert!(p.iter().any(|s| s.text == "bold" && s.style & STRONG != 0));
        assert!(p.iter().any(|s| s.text == "code" && s.style & CODE != 0));
        assert!(p.iter().any(|s| s.text == "a link" && s.link.as_deref() == Some("https://x.org")));
    }

    #[test]
    fn bare_urls_become_links() {
        let d = parse("See https://example.com/page for more.");
        let Body::Para(p) = &d.blocks[0].body else { panic!() };
        assert!(p.iter().any(|s| s.text == "https://example.com/page" && s.link.is_some()));
    }

    #[test]
    fn lists_and_tasks() {
        let d = parse("- a\n- [x] b\n  1. inner\n");
        assert_eq!(d.blocks[0].marker, Some(Marker::Bullet));
        assert_eq!(d.blocks[1].marker, Some(Marker::Task(true)));
        assert_eq!(d.blocks[2].marker, Some(Marker::Number(1)));
        assert_eq!(d.blocks[2].depth, 2);
    }

    #[test]
    fn code_blocks_tables_quotes() {
        let d = parse("```rust\nfn main() {}\n```\n\n> quoted\n\n| a | b |\n|---|--:|\n| 1 | 2 |\n");
        assert_eq!(
            d.blocks[0].body,
            Body::Code {
                lang: "rust".into(),
                text: "fn main() {}".into()
            }
        );
        assert_eq!(d.blocks[1].quote, 1);
        let Body::Table { align, head, rows } = &d.blocks[2].body else { panic!() };
        assert_eq!(align, &[Align::Left, Align::Right]);
        assert_eq!(text(&head[1]), "b");
        assert_eq!(text(&rows[0][0]), "1");
    }

    #[test]
    fn html_blocks_keep_their_text() {
        let d = parse("<p align=\"center\">Hello<br>World</p>\n");
        let lines: Vec<String> = d
            .blocks
            .iter()
            .filter_map(|b| match &b.body {
                Body::Para(p) => Some(text(p)),
                _ => None,
            })
            .collect();
        assert_eq!(lines, ["Hello", "World"]);
    }
}
