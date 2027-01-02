//! What a program above is given has one number.
//!
//!
//!
//!
//! The form is read from the sources: every public item that `src/lib.rs` has or hands on, but what it
//! hides from the docs, with its public fields, its public functions and the names of the traits it
//! has; the same of the whole module `testing`. All without comments and the bodies of functions.

use std::collections::BTreeSet;
use std::path::Path;

use proc_macro2::{Delimiter, TokenStream, TokenTree};
use quote::{ToTokens, quote};
use sha2::{Digest, Sha256};
use syn::{Attribute, Fields, ImplItem, Item, TraitItem, UseTree, Visibility};

/// The crates whose items a program is given, by the name they have in `use`, and their sources. The
/// commands hand on what `ifpdf-program` has.
const CRATES: [(&str, &str); 4] = [
    ("", concat!(env!("CARGO_MANIFEST_DIR"), "/src")),
    (
        "ifpdf_view_commands",
        concat!(env!("CARGO_MANIFEST_DIR"), "/../ifpdf-view-commands/src"),
    ),
    (
        "ifpdf_view_commands",
        concat!(env!("CARGO_MANIFEST_DIR"), "/../ifpdf-program/src"),
    ),
    (
        "ifpdf_view_updates",
        concat!(env!("CARGO_MANIFEST_DIR"), "/../ifpdf-view-updates/src"),
    ),
];

fn public(seen: &Visibility) -> bool {
    matches!(seen, Visibility::Public(_))
}

fn says(attribute: &Attribute, word: &str) -> bool {
    attribute.to_token_stream().to_string().contains(word)
}

fn hidden(attributes: &[Attribute]) -> bool {
    attributes.iter().any(|one| says(one, "doc (hidden)"))
}

/// Of the attributes, those a program above feels.
fn felt(attributes: &mut Vec<Attribute>) {
    attributes.retain(|one| {
        ["derive", "non_exhaustive", "must_use"]
            .iter()
            .any(|name| one.path().is_ident(name))
    });
}

fn fields(fields: &mut Fields, all: bool) {
    let mut own = false;
    let keep = |mut field: syn::Field| {
        felt(&mut field.attrs);
        let kept = all || public(&field.vis);
        own |= !kept;
        kept.then_some(field)
    };
    match fields {
        Fields::Named(named) => {
            named.named = std::mem::take(&mut named.named)
                .into_iter()
                .filter_map(keep)
                .collect()
        }
        Fields::Unnamed(bare) => {
            bare.unnamed = std::mem::take(&mut bare.unnamed)
                .into_iter()
                .filter_map(keep)
                .collect()
        }
        Fields::Unit => {}
    }
    // That there are fields of its own is felt: a program cannot write such a type whole.
    if own && let Fields::Named(named) = fields {
        named.named.push(syn::parse_quote!(own: ()));
    }
}

/// The names `tree` hands on, each with the crate it is of.
fn handed(tree: &UseTree, of: &str, out: &mut BTreeSet<(String, String)>) {
    match tree {
        UseTree::Path(path) => {
            let first = path.ident.to_string();
            let known = CRATES.iter().any(|(name, _)| *name == first);
            handed(&path.tree, if known { &first } else { of }, out);
        }
        UseTree::Name(name) => drop(out.insert((of.to_string(), name.ident.to_string()))),
        UseTree::Group(group) => group.items.iter().for_each(|tree| handed(tree, of, out)),
        other => panic!("a name handed on by itself: {}", other.to_token_stream()),
    }
}

/// Every source of `folder` but tests, parsed.
fn sources(folder: &Path, out: &mut Vec<Item>) {
    let mut paths: Vec<_> = (std::fs::read_dir(folder).expect("a folder of sources"))
        .map(|entry| entry.expect("an entry").path())
        .collect();
    paths.sort();
    for path in paths {
        let name = path
            .file_stem()
            .and_then(|name| name.to_str())
            .expect("a name");
        if path.is_dir() {
            sources(&path, out);
        } else if path.extension().is_some_and(|end| end == "rs") && !name.ends_with("tests") {
            let source = std::fs::read_to_string(&path).expect("a source");
            let file = syn::parse_file(&source).unwrap_or_else(|error| panic!("{path:?}: {error}"));
            out.extend(file.items);
        }
    }
}

/// The public item, as a program sees it, with its name.
fn item(item: &Item) -> Option<(String, String)> {
    let mut item = item.clone();
    let name = match &mut item {
        Item::Struct(it) if public(&it.vis) && !hidden(&it.attrs) => {
            felt(&mut it.attrs);
            fields(&mut it.fields, false);
            &it.ident
        }
        Item::Enum(it) if public(&it.vis) && !hidden(&it.attrs) => {
            felt(&mut it.attrs);
            for variant in &mut it.variants {
                felt(&mut variant.attrs);
                fields(&mut variant.fields, true);
            }
            &it.ident
        }
        Item::Trait(it) if public(&it.vis) && !hidden(&it.attrs) => {
            felt(&mut it.attrs);
            for one in &mut it.items {
                if let TraitItem::Fn(one) = one {
                    felt(&mut one.attrs);
                    one.default = one.default.take().map(|_| syn::parse_quote!({}));
                }
            }
            &it.ident
        }
        Item::Type(it) if public(&it.vis) && !hidden(&it.attrs) => {
            it.attrs.clear();
            &it.ident
        }
        Item::Const(it) if public(&it.vis) && !hidden(&it.attrs) => {
            it.attrs.clear();
            &it.ident
        }
        Item::Fn(it) if public(&it.vis) && !hidden(&it.attrs) => {
            felt(&mut it.attrs);
            *it.block = syn::parse_quote!({});
            &it.sig.ident
        }
        _ => return None,
    };
    Some((name.to_string(), item.to_token_stream().to_string()))
}

/// What an `impl` gives the type `name`: its public functions, or the trait it has.
fn given(item: &Item, name: &str) -> Vec<String> {
    let Item::Impl(it) = item else {
        return Vec::new();
    };
    let of = matches!(&*it.self_ty, syn::Type::Path(path) if path.path.segments.last().is_some_and(|last| last.ident == name));
    if !of {
        return Vec::new();
    }
    if let Some((_, of, _)) = &it.trait_ {
        return vec![quote!(impl #of for #name).to_string()];
    }
    let public = it.items.iter().filter_map(|one| match one {
        ImplItem::Fn(one) if public(&one.vis) && !hidden(&one.attrs) => {
            Some(one.sig.to_token_stream())
        }
        ImplItem::Const(one) if public(&one.vis) && !hidden(&one.attrs) => {
            let (name, of) = (&one.ident, &one.ty);
            Some(quote!(const #name: #of))
        }
        _ => None,
    });
    public.map(|one| format!("{name}: {one}")).collect()
}

/// The heads of the public functions a macro writes.
fn of_macro(tokens: TokenStream, out: &mut Vec<String>) {
    let mut head: Option<TokenStream> = None;
    for token in tokens {
        match &token {
            TokenTree::Group(group) if group.delimiter() == Delimiter::Brace => {
                out.extend(head.take().map(|head| head.to_string()));
                of_macro(group.stream(), out);
            }
            TokenTree::Ident(word) if word == "fn" => head = Some(token.into()),
            _ => head
                .iter_mut()
                .for_each(|head| head.extend([token.clone()])),
        }
    }
}

/// The form, a line for each thing a program above can name. Of two modules of a crate with a public
/// item of one name both are taken.
fn form() -> Vec<String> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let parsed = |name: &str| {
        let source = std::fs::read_to_string(root.join(name)).expect("a source");
        syn::parse_file(&source).expect("it parses").items
    };
    let mut names = BTreeSet::new();
    for one in parsed("lib.rs") {
        match &one {
            Item::Use(it) if public(&it.vis) && !hidden(&it.attrs) => {
                handed(&it.tree, "", &mut names)
            }
            one => names.extend(item(one).map(|(name, _)| (String::new(), name))),
        }
    }
    let mut missing = names.clone();
    let mut out = Vec::new();
    for (of, folder) in CRATES {
        let mut items = Vec::new();
        sources(Path::new(folder), &mut items);
        for (_, name) in names.iter().filter(|(own, _)| own == of) {
            let found: Vec<String> = (items.iter().filter_map(item))
                .filter_map(|(own, text)| (own == *name).then_some(text))
                .collect();
            if !found.is_empty() {
                missing.remove(&(of.to_string(), name.clone()));
            }
            out.extend(found);
            out.extend(items.iter().flat_map(|one| given(one, name)));
        }
    }
    assert!(
        missing.is_empty(),
        "found in no crate of CRATES: {missing:?}"
    );
    let testing = parsed("testing.rs");
    for one in &testing {
        if let Some((name, text)) = item(one) {
            out.push(text);
            out.extend(testing.iter().flat_map(|one| given(one, &name)));
        }
        if let Item::Macro(one) = one {
            of_macro(one.mac.tokens.clone(), &mut out);
        }
    }
    out.sort();
    out
}

#[test]
fn the_form_has_its_number() {
    let form = form().join("\n");
    let digest: String = (Sha256::digest(&form)
        .iter()
        .map(|byte| format!("{byte:02x}")))
    .collect();
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let text = |name: &str| std::fs::read_to_string(root.join(name)).expect("a text");
    let changes = text("tests/CHANGES.md");
    let number = (changes.lines().find_map(|line| line.strip_prefix("## "))).expect("a section");
    assert_eq!(
        text("tests/form.txt").trim(),
        format!("{number} {digest}"),
        "what a program above is given has changed: a section with the next number in CHANGES.md says \
         what was, what is and what to write instead; then this line into tests/form.txt"
    );
}
