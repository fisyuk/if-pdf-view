



use std::collections::BTreeMap;

use ifpdf_view_commands::{Language, Offer, Platform, Registrar, standard_shortcuts};

use crate::page::{Block, Inline, Source, is_own_tab};
use crate::{Context, Help, PICTURES};

/// Every tool, panel and check of the registry, as `covered` of [`Help::check`] takes them:
/// `tool:`, `panel:` and `check:` references.
pub fn functions(registrar: &Registrar) -> Vec<String> {
    let tools = registrar
        .tools()
        .map(|(_, tool)| format!("tool:{}", tool.id));
    let panels = (registrar.panels()).map(|(_, panel)| format!("panel:{}", panel.spec().id));
    let checks = (registrar.checks()).map(|(_, check)| format!("check:{}", check.spec().id));
    tools.chain(panels).chain(checks).collect()
}

impl Help {










    pub fn check(&self, registrar: &Registrar, covered: &[String]) -> Vec<String> {
        let mut out: Vec<String> = self.problems().iter().map(ToString::to_string).collect();
        let offer = Offer::default();
        let keys = standard_shortcuts(registrar, &offer, Platform::Linux);
        for language in ["en", "ru"] {
            let cx = Context {
                registrar,
                offer: &offer,
                keys: &keys,
                language: Language::new(language),
                platform: Platform::Linux,
                app: "ifPDF View",
                since: None,
            };
            for id in self.page_ids() {
                for problem in self.reference_problems(id, language, &cx) {
                    out.push(format!("{}: {problem}", self.short(id, language)));
                }
            }
        }
        // Each covered reference with who brings its page, and whether the page names its extension.
        let mut covers = Vec::new();
        for (id, files) in &self.pages {
            if let Some(Ok(source)) = &files.en {
                let extension = source.head.extension.as_deref();
                if let Some(of) = extension.filter(|of| !registrar.extensions().contains(of)) {
                    let file = self.short(id, "en");
                    out.push(format!(
                        "{file}: `extension: {of}`, which nobody registered"
                    ));
                }
                for reference in &source.head.covers {
                    if !self.resolves(registrar, reference) {
                        let file = self.short(id, "en");
                        out.push(format!(
                            "{file}: covers `{reference}`, which the registry has not"
                        ));
                    }
                    covers.push((reference, files.by, extension.is_some()));
                }
            }
        }
        let mut tabs: Vec<&String> = (covers.iter().map(|(reference, ..)| *reference))
            .filter(|reference| reference.starts_with("tab:"))
            .collect();
        tabs.sort();
        tabs.dedup();
        for function in covered.iter().chain(tabs) {
            let pages = || {
                covers
                    .iter()
                    .filter(|(reference, ..)| *reference == function)
            };
            let of_view = pages().filter(|(_, by, _)| by.is_none()).count();
            let named = pages().any(|(_, by, named)| by.is_some() && *named);
            match (of_view, pages().count()) {
                (_, 1) => {}
                (1, 2) if named => {}
                (1, 2) => out.push(format!(
                    "`{function}` is covered by a page of View and by one that names no `extension`"
                )),
                (_, pages) => {
                    out.push(format!("`{function}` is covered by {pages} pages, not one"));
                }
            }
        }
        for entry in self.entries() {
            for reference in &entry.pages {
                if !self.resolves(registrar, reference) {
                    let file = self.entry_file(&entry.name);
                    out.push(format!("{file}: `{reference}` resolves to nothing"));
                }
            }
        }
        self.check_addresses(&mut out);
        self.check_added(&mut out);
        out
    }

    /// The problems of what the addresses of the site are made of.
    fn check_addresses(&self, out: &mut Vec<String>) {
        let headings = |source: &Source| {
            let of = |block: &&Block<Inline>| matches!(block, Block::Heading(_));
            source.blocks.iter().filter(of).count()
        };
        // Each old id with the file that names it first.
        let mut old: BTreeMap<&str, String> = BTreeMap::new();
        for (id, files) in &self.pages {
            if id == PICTURES {
                out.push(format!(
                    "{}: `{PICTURES}` is no page id: its address is the folder of the pictures",
                    self.short(id, "en")
                ));
            }
            let Some(Ok(en)) = &files.en else {
                continue;
            };
            if let Some(Ok(ru)) = &files.ru
                && headings(en) != headings(ru)
            {
                out.push(format!(
                    "{}: {} headings, not {} as in the English file",
                    self.short(id, "ru"),
                    headings(ru),
                    headings(en)
                ));
            }
            for was in &en.head.was {
                let file = self.short(id, "en");
                if self.has_page(was) {
                    out.push(format!("{file}: `was` names `{was}`, which is a page"));
                } else if was == PICTURES {
                    out.push(format!(
                        "{file}: `was` names `{was}`, the folder of the pictures"
                    ));
                } else if let Some(first) = old.get(was.as_str()) {
                    out.push(format!("{file}: `was` names `{was}`, as {first} does"));
                } else {
                    old.insert(was, file);
                }
            }
        }
    }

    /// Whether `kind:id` names a function of the registry, or `page:` a page.
    fn resolves(&self, registrar: &Registrar, reference: &str) -> bool {
        let Some((kind, id)) = reference.split_once(':') else {
            return false;
        };
        match kind {
            "tool" => registrar.tools().any(|(_, tool)| tool.id == id),
            "panel" => registrar.panels().any(|(_, panel)| panel.spec().id == id),
            "check" => registrar.checks().any(|(_, check)| check.spec().id == id),
            "cmd" => registrar
                .registry()
                .specs()
                .any(|spec| spec.id.as_str() == id),
            "tab" => is_own_tab(id) || registrar.settings_tabs().any(|tab| tab == id),
            "page" => self.has_page(id),
            _ => false,
        }
    }


    fn check_added(&self, out: &mut Vec<String>) {
        for (id, files) in &self.pages {
            let Some(by) = files.by else {
                continue;
            };
            for (language, file) in [("en", &files.en), ("ru", &files.ru)] {
                let name = self.short(id, language);
                let source = match file {
                    None => {
                        out.push(format!("{name}: no such file, though the page is there"));
                        continue;
                    }
                    // Told among the files that do not parse.
                    Some(Err(_)) => continue,
                    Some(Ok(source)) => source,
                };
                for related in &source.head.related {
                    if !self.has_page(related) {
                        out.push(format!("{name}: `related` names no page `{related}`"));
                    }
                }
                for block in &source.blocks {
                    match block {
                        Block::Picture(scene) if self.scene(scene).is_none() => {
                            out.push(format!("{name}: no scene `{scene}`"));
                        }
                        // One of View's or its own, not of another module's, which may be away.
                        Block::Diagram(diagram)
                            if (self.diagrams.get(diagram))
                                .is_none_or(|each| each.by.is_some_and(|of| of != by)) =>
                        {
                            out.push(format!("{name}: no diagram `{diagram}`"));
                        }
                        _ => {}
                    }
                }
            }
            let lines = self.contents.iter().filter(|(_, each)| each == id).count();
            if lines != 1 {
                out.push(format!(
                    "{by}: the page `{id}` stands {lines} times in the contents, not once"
                ));
            }
        }
    }
}
