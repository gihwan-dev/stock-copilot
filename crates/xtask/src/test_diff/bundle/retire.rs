use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet};

use proc_macro2::{Delimiter, TokenStream, TokenTree};
use quote::ToTokens;
use syn::visit::Visit;
use syn::visit_mut::VisitMut;

use crate::check_support::Finding;
use crate::test_diff::crates::crate_roots;
use crate::test_diff::modules::Scan;
use crate::test_diff::{Files, Rule, in_scope, scan};

use super::helpers::{
    self, Helper, Reach, chains_label, involved, remaining, scope_prefix, test_under,
};
use super::parse::{Bundle, CONFIRM_KEY, Confirmation, RetireEntry, Symbol, SymbolEntry};

type Findings = BTreeSet<Finding<Rule>>;

const TESTKIT_PREFIX: &str = "crates/testkit/";
const TESTKIT_CRATES: &str = "crates/testkit";
const TEST_DIRECTORIES: [&str; 2] = ["tests", "benches"];
const MODULE_FILE: &str = "mod.rs";
const SYNTHESIS_MACROS: [&str; 2] = ["include", "concat_idents"];
const SYNTHESIS_SUFFIX: &str = "paste";
const SYNTHESIS_IMPORTS: [&str; 2] = ["paste", "concat_idents"];
const PATH_ATTRIBUTE: &str = "path";
const CFG_ATTR: &str = "cfg_attr";
const MODULE_KEYWORD: &str = "mod";
const RULES_MACRO: &str = "macro_rules";
const QUOTING_MACROS: [&str; 3] = ["parse_quote", "quote", "quote_spanned"];
const CONFIRM_SHARED: &str = "공용 정의";
const CONFIRM_TESTKIT: &str = "testkit 계열 정의";
const CONFIRM_HELPER: &str = "도우미 경유";
const RENAMED_PLACEHOLDER: &str = "__retired_definition__";
const DEFINITION_KINDS: [&str; 10] = [
    "fn",
    "struct",
    "enum",
    "union",
    "trait",
    "type",
    "const",
    "static",
    "macro_rules",
    "mod",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Region {
    Product,
    Testing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Synthesis {
    Absent,
    Present,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Shape {
    Body(String),
    Opaque,
}

type DefinitionShapes = BTreeMap<String, Vec<Shape>>;

#[derive(Debug, Clone)]
enum FileCode {
    Parsed {
        identifiers: BTreeSet<String>,
        definitions: DefinitionShapes,
        synthesis: Synthesis,
        macro_modules: Redirection,
        quoted: BTreeSet<String>,
        rules: BTreeSet<String>,
    },
    Unparsed,
}

struct CodeIndex {
    product: BTreeMap<String, FileCode>,
    redirected: BTreeSet<String>,
    shapes: BTreeMap<Shape, BTreeSet<String>>,
}

fn attribute_streams(tokens: TokenStream) -> Vec<TokenStream> {
    let list: Vec<TokenTree> = tokens.into_iter().collect();
    let mut streams = Vec::new();
    let mut index = 0_usize;
    while let (Some(TokenTree::Punct(hash)), Some(TokenTree::Group(group))) =
        (list.get(index), list.get(index.saturating_add(1)))
    {
        if hash.as_char() != '#' || group.delimiter() != Delimiter::Bracket {
            break;
        }
        streams.push(group.stream());
        index = index.saturating_add(2);
    }
    streams
}

fn test_attribute(stream: &TokenStream) -> Region {
    let tokens: Vec<TokenTree> = stream.clone().into_iter().collect();
    if let [TokenTree::Ident(name), TokenTree::Group(inner)] = tokens.as_slice()
        && name == "cfg"
        && inner.delimiter() == Delimiter::Parenthesis
        && inner.stream().to_string().trim() == "test"
    {
        return Region::Testing;
    }
    let mut last = None;
    for token in tokens {
        match token {
            TokenTree::Ident(ident) => last = Some(crate::rust_names::ident(&ident)),
            TokenTree::Punct(punct) if punct.as_char() == ':' => {}
            TokenTree::Group(_) | TokenTree::Punct(_) | TokenTree::Literal(_) => break,
        }
    }
    if last.as_deref() == Some("test") {
        Region::Testing
    } else {
        Region::Product
    }
}

fn region_of(tokens: TokenStream) -> Region {
    if attribute_streams(tokens)
        .iter()
        .any(|stream| test_attribute(stream) == Region::Testing)
    {
        Region::Testing
    } else {
        Region::Product
    }
}

fn outside_tests<T: ToTokens>(item: &T) -> bool {
    region_of(item.to_token_stream()) == Region::Product
}

struct StripTests;

impl VisitMut for StripTests {
    fn visit_file_mut(&mut self, i: &mut syn::File) {
        i.items.retain(outside_tests);
        syn::visit_mut::visit_file_mut(self, i);
    }

    fn visit_item_mod_mut(&mut self, i: &mut syn::ItemMod) {
        if let Some((_, items)) = &mut i.content {
            items.retain(outside_tests);
        }
        syn::visit_mut::visit_item_mod_mut(self, i);
    }

    fn visit_item_impl_mut(&mut self, i: &mut syn::ItemImpl) {
        i.items.retain(outside_tests);
        syn::visit_mut::visit_item_impl_mut(self, i);
    }

    fn visit_item_trait_mut(&mut self, i: &mut syn::ItemTrait) {
        i.items.retain(outside_tests);
        syn::visit_mut::visit_item_trait_mut(self, i);
    }

    fn visit_block_mut(&mut self, i: &mut syn::Block) {
        i.stmts.retain(|statement| {
            if let syn::Stmt::Item(item) = statement {
                outside_tests(item)
            } else {
                true
            }
        });
        syn::visit_mut::visit_block_mut(self, i);
    }
}

fn renamed_tokens(stream: TokenStream, name: &str) -> TokenStream {
    stream
        .into_iter()
        .map(|token| match token {
            TokenTree::Ident(ident) if crate::rust_names::ident(&ident) == name => {
                TokenTree::Ident(proc_macro2::Ident::new(RENAMED_PLACEHOLDER, ident.span()))
            }
            TokenTree::Group(group) => {
                let mut renamed = proc_macro2::Group::new(
                    group.delimiter(),
                    renamed_tokens(group.stream(), name),
                );
                renamed.set_span(group.span());
                TokenTree::Group(renamed)
            }
            TokenTree::Ident(_) | TokenTree::Punct(_) | TokenTree::Literal(_) => token,
        })
        .collect()
}

fn without_attributes_and_visibility(stream: TokenStream) -> TokenStream {
    let list: Vec<TokenTree> = stream.into_iter().collect();
    let mut index = 0_usize;
    while let (Some(TokenTree::Punct(hash)), Some(TokenTree::Group(group))) =
        (list.get(index), list.get(index.saturating_add(1)))
    {
        if hash.as_char() != '#' || group.delimiter() != Delimiter::Bracket {
            break;
        }
        index = index.saturating_add(2);
    }
    if let Some(TokenTree::Ident(keyword)) = list.get(index)
        && keyword == "pub"
    {
        index = index.saturating_add(1);
        if let Some(TokenTree::Group(group)) = list.get(index)
            && group.delimiter() == Delimiter::Parenthesis
        {
            index = index.saturating_add(1);
        }
    }
    list.into_iter().skip(index).collect()
}

fn body_shape<T: ToTokens>(item: &T, name: &str) -> Shape {
    Shape::Body(
        renamed_tokens(
            without_attributes_and_visibility(item.to_token_stream()),
            name,
        )
        .to_string(),
    )
}

#[derive(Default)]
struct Definitions {
    names: DefinitionShapes,
}

impl Definitions {
    fn add_shape(&mut self, ident: &syn::Ident, shape: impl FnOnce(&str) -> Shape) {
        let name = crate::rust_names::ident(ident);
        let made = shape(&name);
        self.names.entry(name).or_default().push(made);
    }

    fn add<T: ToTokens>(&mut self, ident: &syn::Ident, item: &T) {
        self.add_shape(ident, |name| body_shape(item, name));
    }
}

impl<'ast> Visit<'ast> for Definitions {
    fn visit_item_fn(&mut self, i: &'ast syn::ItemFn) {
        self.add(&i.sig.ident, i);
        syn::visit::visit_item_fn(self, i);
    }
    fn visit_item_struct(&mut self, i: &'ast syn::ItemStruct) {
        self.add(&i.ident, i);
        syn::visit::visit_item_struct(self, i);
    }
    fn visit_item_enum(&mut self, i: &'ast syn::ItemEnum) {
        self.add(&i.ident, i);
        syn::visit::visit_item_enum(self, i);
    }
    fn visit_item_union(&mut self, i: &'ast syn::ItemUnion) {
        self.add(&i.ident, i);
        syn::visit::visit_item_union(self, i);
    }
    fn visit_item_trait(&mut self, i: &'ast syn::ItemTrait) {
        self.add(&i.ident, i);
        syn::visit::visit_item_trait(self, i);
    }
    fn visit_item_trait_alias(&mut self, i: &'ast syn::ItemTraitAlias) {
        self.add(&i.ident, i);
        syn::visit::visit_item_trait_alias(self, i);
    }
    fn visit_item_type(&mut self, i: &'ast syn::ItemType) {
        self.add(&i.ident, i);
        syn::visit::visit_item_type(self, i);
    }
    fn visit_item_const(&mut self, i: &'ast syn::ItemConst) {
        self.add(&i.ident, i);
        syn::visit::visit_item_const(self, i);
    }
    fn visit_item_static(&mut self, i: &'ast syn::ItemStatic) {
        self.add(&i.ident, i);
        syn::visit::visit_item_static(self, i);
    }
    fn visit_item_mod(&mut self, i: &'ast syn::ItemMod) {
        self.add_shape(&i.ident, |_| Shape::Opaque);
        syn::visit::visit_item_mod(self, i);
    }
    fn visit_impl_item_fn(&mut self, i: &'ast syn::ImplItemFn) {
        self.add(&i.sig.ident, i);
        syn::visit::visit_impl_item_fn(self, i);
    }
    fn visit_impl_item_const(&mut self, i: &'ast syn::ImplItemConst) {
        self.add(&i.ident, i);
        syn::visit::visit_impl_item_const(self, i);
    }
    fn visit_impl_item_type(&mut self, i: &'ast syn::ImplItemType) {
        self.add(&i.ident, i);
        syn::visit::visit_impl_item_type(self, i);
    }
    fn visit_trait_item_fn(&mut self, i: &'ast syn::TraitItemFn) {
        self.add(&i.sig.ident, i);
        syn::visit::visit_trait_item_fn(self, i);
    }
    fn visit_trait_item_const(&mut self, i: &'ast syn::TraitItemConst) {
        self.add(&i.ident, i);
        syn::visit::visit_trait_item_const(self, i);
    }
    fn visit_trait_item_type(&mut self, i: &'ast syn::TraitItemType) {
        self.add(&i.ident, i);
        syn::visit::visit_trait_item_type(self, i);
    }
}

fn synthesizing(name: &str) -> bool {
    SYNTHESIS_MACROS.contains(&name) || name.ends_with(SYNTHESIS_SUFFIX)
}

fn imports_synthesis(tree: &syn::UseTree) -> Synthesis {
    let (ident, rest) = match tree {
        syn::UseTree::Path(step) => (Some(&step.ident), Some(&*step.tree)),
        syn::UseTree::Name(leaf) => (Some(&leaf.ident), None),
        syn::UseTree::Rename(leaf) => (Some(&leaf.ident), None),
        syn::UseTree::Glob(_) => (None, None),
        syn::UseTree::Group(group) => {
            return if group
                .items
                .iter()
                .any(|item| imports_synthesis(item) == Synthesis::Present)
            {
                Synthesis::Present
            } else {
                Synthesis::Absent
            };
        }
    };
    let named = ident
        .is_some_and(|found| SYNTHESIS_IMPORTS.contains(&crate::rust_names::ident(found).as_str()));
    if named || rest.is_some_and(|inner| imports_synthesis(inner) == Synthesis::Present) {
        Synthesis::Present
    } else {
        Synthesis::Absent
    }
}

struct SynthesisImports {
    found: Synthesis,
}

impl<'ast> Visit<'ast> for SynthesisImports {
    fn visit_item_use(&mut self, i: &'ast syn::ItemUse) {
        if imports_synthesis(&i.tree) == Synthesis::Present {
            self.found = Synthesis::Present;
        }
    }

    fn visit_item_extern_crate(&mut self, i: &'ast syn::ItemExternCrate) {
        if SYNTHESIS_IMPORTS.contains(&crate::rust_names::ident(&i.ident).as_str()) {
            self.found = Synthesis::Present;
        }
    }
}

fn collect_identifiers(
    stream: TokenStream,
    found: &mut BTreeSet<String>,
    synthesis: &mut Synthesis,
) {
    let tokens: Vec<TokenTree> = stream.into_iter().collect();
    for (index, token) in tokens.iter().enumerate() {
        match token {
            TokenTree::Ident(ident) => {
                let name = crate::rust_names::ident(ident);
                let invoked = match tokens.get(index.saturating_add(1)) {
                    Some(TokenTree::Punct(punct)) => punct.as_char() == '!',
                    Some(TokenTree::Group(_) | TokenTree::Ident(_) | TokenTree::Literal(_))
                    | None => false,
                };
                if invoked && synthesizing(&name) {
                    *synthesis = Synthesis::Present;
                }
                found.insert(name);
            }
            TokenTree::Group(group) => collect_identifiers(group.stream(), found, synthesis),
            TokenTree::Punct(_) | TokenTree::Literal(_) => {}
        }
    }
}

fn path_attribute_tokens(stream: TokenStream) -> bool {
    let tokens: Vec<TokenTree> = stream.into_iter().collect();
    match tokens.first() {
        Some(TokenTree::Ident(name)) if name == PATH_ATTRIBUTE => true,
        Some(TokenTree::Ident(name)) if name == CFG_ATTR => {
            mentions_path(tokens.into_iter().collect())
        }
        Some(
            TokenTree::Ident(_) | TokenTree::Group(_) | TokenTree::Punct(_) | TokenTree::Literal(_),
        )
        | None => false,
    }
}

fn declares_module(stream: TokenStream) -> bool {
    let tokens: Vec<TokenTree> = stream.into_iter().collect();
    tokens.iter().enumerate().any(|(index, token)| {
        let next = tokens.get(index.saturating_add(1));
        match token {
            TokenTree::Ident(ident) if ident == MODULE_KEYWORD => true,
            TokenTree::Punct(hash) if hash.as_char() == '#' => match next {
                Some(TokenTree::Group(group)) if group.delimiter() == Delimiter::Bracket => {
                    path_attribute_tokens(group.stream())
                }
                Some(
                    TokenTree::Group(_)
                    | TokenTree::Ident(_)
                    | TokenTree::Punct(_)
                    | TokenTree::Literal(_),
                )
                | None => false,
            },
            TokenTree::Group(group) => declares_module(group.stream()),
            TokenTree::Ident(_) | TokenTree::Punct(_) | TokenTree::Literal(_) => false,
        }
    })
}

fn metavariable_attribute(stream: TokenStream) -> bool {
    let tokens: Vec<TokenTree> = stream.into_iter().collect();
    tokens.iter().enumerate().any(|(index, token)| match token {
        TokenTree::Punct(hash) if hash.as_char() == '#' => {
            let after = match tokens.get(index.saturating_add(1)) {
                Some(TokenTree::Punct(bang)) if bang.as_char() == '!' => {
                    tokens.get(index.saturating_add(2))
                }
                other => other,
            };
            match after {
                Some(TokenTree::Group(group)) if group.delimiter() == Delimiter::Bracket => {
                    attribute_takes_metavariable(group.stream())
                }
                Some(
                    TokenTree::Group(_)
                    | TokenTree::Ident(_)
                    | TokenTree::Punct(_)
                    | TokenTree::Literal(_),
                )
                | None => false,
            }
        }
        TokenTree::Group(group) => metavariable_attribute(group.stream()),
        TokenTree::Ident(_) | TokenTree::Punct(_) | TokenTree::Literal(_) => false,
    })
}

fn attribute_takes_metavariable(stream: TokenStream) -> bool {
    let tokens: Vec<TokenTree> = stream.into_iter().collect();
    match tokens.first() {
        Some(TokenTree::Punct(dollar)) if dollar.as_char() == '$' => true,
        Some(TokenTree::Ident(name)) if name == CFG_ATTR => {
            mentions_metavariable(tokens.into_iter().collect())
        }
        Some(
            TokenTree::Ident(_) | TokenTree::Group(_) | TokenTree::Punct(_) | TokenTree::Literal(_),
        )
        | None => false,
    }
}

fn mentions_metavariable(stream: TokenStream) -> bool {
    stream.into_iter().any(|token| match token {
        TokenTree::Punct(punct) => punct.as_char() == '$',
        TokenTree::Group(group) => mentions_metavariable(group.stream()),
        TokenTree::Ident(_) | TokenTree::Literal(_) => false,
    })
}

fn last_segment(path: &syn::Path) -> Option<String> {
    path.segments
        .last()
        .map(|segment| crate::rust_names::ident(&segment.ident))
}

struct MacroModules {
    found: Redirection,
    quoted: BTreeSet<String>,
    rules: BTreeSet<String>,
}

impl<'ast> Visit<'ast> for MacroModules {
    fn visit_item_macro(&mut self, i: &'ast syn::ItemMacro) {
        if declares_module(i.mac.tokens.clone()) {
            self.found = Redirection::Present;
        }
        if i.mac.path.is_ident(RULES_MACRO) {
            if let Some(name) = &i.ident {
                self.rules.insert(crate::rust_names::ident(name));
            }
            if metavariable_attribute(i.mac.tokens.clone()) {
                self.found = Redirection::Present;
            }
        }
        syn::visit::visit_item_macro(self, i);
    }

    fn visit_stmt_macro(&mut self, i: &'ast syn::StmtMacro) {
        if declares_module(i.mac.tokens.clone()) {
            self.found = Redirection::Present;
        }
        syn::visit::visit_stmt_macro(self, i);
    }

    fn visit_expr_macro(&mut self, i: &'ast syn::ExprMacro) {
        if declares_module(i.mac.tokens.clone()) {
            match last_segment(&i.mac.path) {
                Some(name) if QUOTING_MACROS.contains(&name.as_str()) => {
                    self.quoted.insert(name);
                }
                Some(_) | None => self.found = Redirection::Present,
            }
        }
        syn::visit::visit_expr_macro(self, i);
    }
}

fn file_code(source: &str) -> FileCode {
    let Ok(mut file) = syn::parse_file(source) else {
        return FileCode::Unparsed;
    };
    StripTests.visit_file_mut(&mut file);
    let mut macro_modules = MacroModules {
        found: Redirection::Absent,
        quoted: BTreeSet::new(),
        rules: BTreeSet::new(),
    };
    macro_modules.visit_file(&file);
    let mut definitions = Definitions::default();
    definitions.visit_file(&file);
    let mut identifiers = BTreeSet::new();
    let mut imports = SynthesisImports {
        found: Synthesis::Absent,
    };
    imports.visit_file(&file);
    let mut synthesis = imports.found;
    collect_identifiers(file.to_token_stream(), &mut identifiers, &mut synthesis);
    FileCode::Parsed {
        identifiers,
        definitions: definitions.names,
        synthesis,
        macro_modules: macro_modules.found,
        quoted: macro_modules.quoted,
        rules: macro_modules.rules,
    }
}

fn integration_file(files: &Files, path: &str) -> bool {
    let segments: Vec<&str> = path.split('/').collect();
    segments.iter().enumerate().any(|(index, segment)| {
        TEST_DIRECTORIES.contains(segment)
            && segments.get(..index).is_some_and(|prefix| {
                files.contains_key(&format!("{}/Cargo.toml", prefix.join("/")))
            })
    })
}

fn child_directory(path: &str, roots: &BTreeSet<String>) -> String {
    let parent = crate::test_diff::modules::parent_directory(path);
    if roots.contains(path) || path.ends_with(&format!("/{MODULE_FILE}")) {
        parent
    } else {
        String::from(path.strip_suffix(".rs").unwrap_or(path))
    }
}

fn mentions_path(stream: TokenStream) -> bool {
    stream.into_iter().any(|token| match token {
        TokenTree::Ident(ident) => ident == PATH_ATTRIBUTE,
        TokenTree::Group(group) => mentions_path(group.stream()),
        TokenTree::Punct(_) | TokenTree::Literal(_) => false,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Redirection {
    Absent,
    Present,
}

fn item_attributes(item: &syn::Item) -> &[syn::Attribute] {
    match item {
        syn::Item::Const(value) => &value.attrs,
        syn::Item::Enum(value) => &value.attrs,
        syn::Item::ExternCrate(value) => &value.attrs,
        syn::Item::Fn(value) => &value.attrs,
        syn::Item::ForeignMod(value) => &value.attrs,
        syn::Item::Impl(value) => &value.attrs,
        syn::Item::Macro(value) => &value.attrs,
        syn::Item::Mod(value) => &value.attrs,
        syn::Item::Static(value) => &value.attrs,
        syn::Item::Struct(value) => &value.attrs,
        syn::Item::Trait(value) => &value.attrs,
        syn::Item::TraitAlias(value) => &value.attrs,
        syn::Item::Type(value) => &value.attrs,
        syn::Item::Union(value) => &value.attrs,
        syn::Item::Use(value) => &value.attrs,
        syn::Item::Verbatim(_) | _ => &[],
    }
}

struct ModuleDeclarations {
    found: Vec<(String, Region)>,
    directory: String,
    region: Region,
}

impl<'ast> Visit<'ast> for ModuleDeclarations {
    fn visit_item(&mut self, i: &'ast syn::Item) {
        let saved_region = self.region;
        if self.region == Region::Product
            && item_attributes(i).iter().any(|attribute| {
                test_attribute(&attribute.meta.to_token_stream()) == Region::Testing
            })
        {
            self.region = Region::Testing;
        }
        if let syn::Item::Mod(module) = i {
            let declared = format!(
                "{}/{}",
                self.directory,
                crate::rust_names::ident(&module.ident)
            );
            if module.content.is_some() {
                let saved_directory = self.directory.clone();
                self.directory = declared;
                syn::visit::visit_item(self, i);
                self.directory = saved_directory;
            } else {
                self.found.push((declared, self.region));
            }
        } else {
            syn::visit::visit_item(self, i);
        }
        self.region = saved_region;
    }
}

struct PathAttributes {
    found: Redirection,
}

impl<'ast> Visit<'ast> for PathAttributes {
    fn visit_attribute(&mut self, i: &'ast syn::Attribute) {
        if path_attribute_tokens(i.meta.to_token_stream()) {
            self.found = Redirection::Present;
        }
        syn::visit::visit_attribute(self, i);
    }
}

struct FileRoles {
    testing: BTreeSet<String>,
    redirected: BTreeSet<String>,
}

type Declared = BTreeMap<String, BTreeSet<Region>>;

fn redirected_files(sources: &BTreeMap<&String, syn::File>) -> BTreeSet<String> {
    sources
        .iter()
        .filter(|(_, parsed)| {
            let mut attributes = PathAttributes {
                found: Redirection::Absent,
            };
            attributes.visit_file(parsed);
            attributes.found == Redirection::Present
        })
        .map(|(path, _)| (*path).clone())
        .collect()
}

fn declarations_of(
    sources: &BTreeMap<&String, syn::File>,
    files: &Files,
    testing: &BTreeSet<String>,
    roots: &BTreeSet<String>,
) -> Declared {
    let mut declared = Declared::new();
    for (path, parsed) in sources {
        let region = if testing.contains(*path) {
            Region::Testing
        } else {
            Region::Product
        };
        let mut declarations = ModuleDeclarations {
            found: Vec::new(),
            directory: child_directory(path, roots),
            region,
        };
        for item in &parsed.items {
            declarations.visit_item(item);
        }
        let candidates = declarations
            .found
            .into_iter()
            .flat_map(|(stem, found_region)| {
                [format!("{stem}.rs"), format!("{stem}/{MODULE_FILE}")]
                    .into_iter()
                    .map(move |candidate| (candidate, found_region))
            })
            .filter(|(candidate, _)| files.contains_key(candidate));
        for (candidate, found_region) in candidates {
            declared.entry(candidate).or_default().insert(found_region);
        }
    }
    declared
}

fn file_roles(files: &Files) -> FileRoles {
    let roots: BTreeSet<String> = crate_roots(files)
        .into_iter()
        .map(|root| root.file)
        .collect();
    let sources: BTreeMap<&String, syn::File> = files
        .iter()
        .filter(|(path, _)| in_scope(path))
        .filter_map(|(path, bytes)| {
            syn::parse_file(&String::from_utf8_lossy(bytes))
                .ok()
                .map(|parsed| (path, parsed))
        })
        .collect();
    let mut testing: BTreeSet<String> = files
        .keys()
        .filter(|path| in_scope(path))
        .filter(|path| path.starts_with(TESTKIT_PREFIX) || integration_file(files, path))
        .cloned()
        .collect();
    let redirected = redirected_files(&sources);
    loop {
        let declared = declarations_of(&sources, files, &testing, &roots);
        let added: Vec<String> = declared
            .into_iter()
            .filter(|(candidate, regions)| {
                !testing.contains(candidate) && !regions.contains(&Region::Product)
            })
            .map(|(candidate, _)| candidate)
            .collect();
        if added.is_empty() {
            return FileRoles {
                testing,
                redirected,
            };
        }
        testing.extend(added);
    }
}

fn shape_index(product: &BTreeMap<String, FileCode>) -> BTreeMap<Shape, BTreeSet<String>> {
    let mut shapes: BTreeMap<Shape, BTreeSet<String>> = BTreeMap::new();
    for (path, code) in product {
        let FileCode::Parsed { definitions, .. } = code else {
            continue;
        };
        let bodies = definitions.iter().flat_map(|(name, found)| {
            found.iter().filter_map(move |shape| match shape {
                Shape::Body(_) => Some((shape, name)),
                Shape::Opaque => None,
            })
        });
        for (shape, name) in bodies {
            shapes
                .entry(shape.clone())
                .or_default()
                .insert(format!("{path}::{name}"));
        }
    }
    shapes
}

impl CodeIndex {
    fn new(files: &Files) -> Self {
        let roles = file_roles(files);
        let product = files
            .iter()
            .filter(|(path, _)| in_scope(path) && !roles.testing.contains(*path))
            .map(|(path, bytes)| (path.clone(), file_code(&String::from_utf8_lossy(bytes))))
            .collect::<BTreeMap<String, FileCode>>();
        let shapes = shape_index(&product);
        Self {
            product,
            redirected: roles.redirected,
            shapes,
        }
    }

    fn body_shapes(&self, name: &str, file: Option<&str>) -> BTreeSet<&Shape> {
        self.product
            .iter()
            .filter(|(path, _)| file.is_none_or(|wanted| wanted == path.as_str()))
            .flat_map(|(_, code)| match code {
                FileCode::Parsed { definitions, .. } => {
                    definitions.get(name).map_or(&[][..], Vec::as_slice)
                }
                FileCode::Unparsed => &[][..],
            })
            .filter(|shape| match shape {
                Shape::Body(_) => true,
                Shape::Opaque => false,
            })
            .collect()
    }

    fn new_copies(&self, shapes: &BTreeSet<&Shape>, base: &Self) -> BTreeSet<&str> {
        shapes
            .iter()
            .filter_map(|shape| {
                self.shapes
                    .get(*shape)
                    .map(|labels| (labels, base.shapes.get(*shape)))
            })
            .flat_map(|(labels, existing)| {
                labels
                    .iter()
                    .filter(move |label| !existing.is_some_and(|known| known.contains(*label)))
            })
            .map(String::as_str)
            .collect()
    }

    fn macro_module_files(&self) -> Vec<&str> {
        let rules: BTreeSet<&String> = self
            .product
            .values()
            .flat_map(|code| match code {
                FileCode::Parsed { rules, .. } => rules.iter().collect::<Vec<_>>(),
                FileCode::Unparsed => Vec::new(),
            })
            .collect();
        self.product
            .iter()
            .filter(|(_, code)| match code {
                FileCode::Parsed {
                    macro_modules,
                    quoted,
                    ..
                } => {
                    *macro_modules == Redirection::Present
                        || quoted.iter().any(|name| rules.contains(name))
                }
                FileCode::Unparsed => false,
            })
            .map(|(path, _)| path.as_str())
            .collect()
    }

    fn definition_count(&self, name: &str) -> usize {
        self.product
            .values()
            .map(|code| match code {
                FileCode::Parsed { definitions, .. } => definitions.get(name).map_or(0, Vec::len),
                FileCode::Unparsed => 0,
            })
            .fold(0_usize, usize::saturating_add)
    }

    fn using_file_count(&self, name: &str) -> usize {
        self.product
            .values()
            .filter(|code| match code {
                FileCode::Parsed { identifiers, .. } => identifiers.contains(name),
                FileCode::Unparsed => false,
            })
            .count()
    }

    fn defining_files(&self, name: &str) -> Vec<&str> {
        self.product
            .iter()
            .filter(|(_, code)| defines(code, name))
            .map(|(path, _)| path.as_str())
            .collect()
    }
}

fn defines(code: &FileCode, name: &str) -> bool {
    match code {
        FileCode::Parsed { definitions, .. } => definitions.contains_key(name),
        FileCode::Unparsed => false,
    }
}

fn defined_in_tests(base_scan: &Scan, name: &str) -> bool {
    base_scan.modules.values().any(|record| {
        record.testing
            && record
                .support
                .keys()
                .any(|(kind, found)| DEFINITION_KINDS.contains(&kind.as_str()) && found == name)
    })
}

fn base_problems(symbol: &Symbol, base: &CodeIndex, base_scan: &Scan) -> Vec<String> {
    let label = symbol.label();
    let mut problems = Vec::new();
    match base.product.get(&symbol.path) {
        None => problems.push(format!(
            "은퇴 거부({label}): 기준 커밋의 제품 코드에 그 파일이 없다"
        )),
        Some(FileCode::Unparsed) => problems.push(format!(
            "은퇴 거부({label}): 기준 커밋의 파일을 구문 분석하지 못해 판정이 애매하다"
        )),
        Some(FileCode::Parsed { definitions, .. }) => {
            if !definitions.contains_key(&symbol.name) {
                problems.push(format!(
                    "은퇴 거부({label}): 기준 커밋의 그 파일에 제품 정의가 없다(매크로 생성·재수출 정의는 판정하지 않는다)"
                ));
            }
        }
    }
    let elsewhere: Vec<&str> = base
        .product
        .iter()
        .filter(|(path, code)| *path != &symbol.path && defines(code, &symbol.name))
        .map(|(path, _)| path.as_str())
        .collect();
    if !elsewhere.is_empty() {
        problems.push(format!(
            "은퇴 거부({label}): 같은 이름의 제품 정의가 다른 파일에도 있어 판정이 애매하다: {}",
            elsewhere.join(", ")
        ));
    }
    if defined_in_tests(base_scan, &symbol.name) {
        problems.push(format!(
            "은퇴 거부({label}): 테스트 코드에 같은 이름의 정의가 있어 판정이 애매하다"
        ));
    }
    problems
}

fn head_problems(symbol: &Symbol, head: &CodeIndex) -> Vec<String> {
    let label = symbol.label();
    let mut remaining = Vec::new();
    let mut unparsed = Vec::new();
    let mut synthesized = Vec::new();
    for (path, code) in &head.product {
        match code {
            FileCode::Unparsed => unparsed.push(path.as_str()),
            FileCode::Parsed {
                identifiers,
                synthesis,
                ..
            } => {
                if identifiers.contains(&symbol.name) {
                    remaining.push(path.as_str());
                }
                if *synthesis == Synthesis::Present {
                    synthesized.push(path.as_str());
                }
            }
        }
    }
    let mut problems = Vec::new();
    if !remaining.is_empty() {
        problems.push(format!(
            "은퇴 거부({label}): 병합 머리의 제품 코드에 심볼이 남아 있다: {}",
            remaining.join(", ")
        ));
    }
    if !unparsed.is_empty() {
        problems.push(format!(
            "은퇴 거부({label}): 병합 머리의 제품 파일을 구문 분석하지 못해 판정이 애매하다: {}",
            unparsed.join(", ")
        ));
    }
    if !synthesized.is_empty() {
        problems.push(format!(
            "은퇴 거부({label}): 식별자를 만들어 내는 매크로가 있어 판정이 애매하다: {}",
            synthesized.join(", ")
        ));
    }
    problems
}

fn renamed_problems(symbol: &Symbol, base: &CodeIndex, head: &CodeIndex) -> Vec<String> {
    let shapes = base.body_shapes(&symbol.name, Some(&symbol.path));
    let copies: Vec<&str> = head.new_copies(&shapes, base).into_iter().collect();
    if copies.is_empty() {
        Vec::new()
    } else {
        vec![format!(
            "은퇴 거부({}): 병합 머리의 제품 코드에 이름만 바꾼 같은 본문의 정의가 있다: {}",
            symbol.label(),
            copies.join(", ")
        )]
    }
}

fn redirect_problems(entry: &RetireEntry, indexes: (&CodeIndex, &CodeIndex)) -> Vec<String> {
    let (base, head) = indexes;
    let files: BTreeSet<&str> = base
        .redirected
        .iter()
        .chain(&head.redirected)
        .map(String::as_str)
        .collect();
    let mut problems = Vec::new();
    if !files.is_empty() {
        problems.push(format!(
            "은퇴 거부({}): #[path]가 붙은 mod 선언이 있어 테스트·제품 파일 구분이 애매하다: {}",
            entry.finding,
            files.into_iter().collect::<Vec<_>>().join(", ")
        ));
    }
    let hidden: BTreeSet<&str> = base
        .macro_module_files()
        .into_iter()
        .chain(head.macro_module_files())
        .collect();
    if !hidden.is_empty() {
        problems.push(format!(
            "은퇴 거부({}): 제품 코드의 매크로 안에 mod 선언이나 #[path]가 있어 모듈 선언을 다 볼 수 없다: {}",
            entry.finding,
            hidden.into_iter().collect::<Vec<_>>().join(", ")
        ));
    }
    problems
}

#[derive(Default)]
struct Leftovers {
    rejected: Vec<String>,
    shared: Vec<String>,
    testkit: Vec<String>,
    helped: Vec<String>,
}

fn helped_labels(
    referenced: Option<&BTreeSet<String>>,
    reach: &Reach,
    base_scan: &Scan,
    indexes: (&CodeIndex, &CodeIndex),
) -> Vec<String> {
    let (base, head) = indexes;
    reach
        .names(base_scan)
        .into_iter()
        .filter(|name| !referenced.is_some_and(|names| names.contains(name)))
        .filter(|name| {
            base.definition_count(name) > 0
                && !defined_in_tests(base_scan, name)
                && head.defining_files(name).is_empty()
        })
        .filter_map(|name| {
            let chains = reach.chains_for(base_scan, &name);
            (!chains.is_empty()).then(|| format!("{name}(도우미 {})", chains_label(&chains)))
        })
        .collect()
}

fn leftovers(
    entry: &RetireEntry,
    referenced: Option<&BTreeSet<String>>,
    base_scan: &Scan,
    reach: &Reach,
    indexes: (&CodeIndex, &CodeIndex),
) -> Leftovers {
    let (base, head) = indexes;
    let listed = symbol_names(entry);
    let mut found = Leftovers {
        helped: helped_labels(referenced, reach, base_scan, indexes),
        ..Leftovers::default()
    };
    let candidates = referenced
        .into_iter()
        .flatten()
        .filter(|name| !listed.contains(name.as_str()))
        .filter(|name| base.definition_count(name) == 1 && !defined_in_tests(base_scan, name));
    for name in candidates {
        let files = head.defining_files(name);
        let label = if files.is_empty() {
            let copies: Vec<&str> = head
                .new_copies(&base.body_shapes(name, None), base)
                .into_iter()
                .collect();
            if copies.is_empty() {
                continue;
            }
            format!("{name}(이름만 바꾼 같은 본문: {})", copies.join(", "))
        } else {
            format!("{name}({})", files.join(", "))
        };
        if base
            .defining_files(name)
            .iter()
            .any(|path| path.starts_with(TESTKIT_CRATES))
        {
            found.testkit.push(label);
        } else if base.using_file_count(name) > 1 {
            found.shared.push(label);
        } else {
            found.rejected.push(label);
        }
    }
    found
}

fn leftover_problems(entry: &RetireEntry, found: &Leftovers) -> Vec<String> {
    let mut problems = Vec::new();
    if !found.rejected.is_empty() {
        problems.push(format!(
            "은퇴 거부({}): 기준 테스트가 참조한, 정의 파일에서만 쓰이던 고유 제품 정의가 병합 머리에 남아 있다: {}",
            entry.finding,
            found.rejected.join(", ")
        ));
    }
    if let Confirmation::Listed(recorded) = &entry.confirm {
        let actual = confirm_lines(found);
        if *recorded != actual {
            problems.push(format!(
                "은퇴 거부({}): {CONFIRM_KEY} 목록이 실제 은퇴 확인 대상과 다르다(초안을 다시 만들어 확인한다): {}",
                entry.finding,
                actual.into_iter().collect::<Vec<_>>().join(", ")
            ));
        }
    }
    problems
}

fn confirm_lines(found: &Leftovers) -> BTreeSet<String> {
    found
        .shared
        .iter()
        .map(|label| format!("{CONFIRM_SHARED}: {label}"))
        .chain(
            found
                .testkit
                .iter()
                .map(|label| format!("{CONFIRM_TESTKIT}: {label}")),
        )
        .chain(
            found
                .helped
                .iter()
                .map(|label| format!("{CONFIRM_HELPER}: {label}")),
        )
        .collect()
}

fn entry_notes(entry: &RetireEntry, found: &Leftovers) -> Vec<String> {
    let mut notes = Vec::new();
    if !found.shared.is_empty() {
        notes.push(format!(
            "은퇴 확인({}): 다른 제품 파일도 쓰는 공용 정의라 남은 것을 거부하지 않았다(승인하는 사람이 본다): {}",
            entry.finding,
            found.shared.join(", ")
        ));
    }
    if !found.testkit.is_empty() {
        notes.push(format!(
            "은퇴 확인({}): testkit 계열 crate의 정의라 남은 것을 거부하지 않았다(승인하는 사람이 본다): {}",
            entry.finding,
            found.testkit.join(", ")
        ));
    }
    if !found.helped.is_empty() {
        notes.push(format!(
            "은퇴 확인({}): 기준 테스트 본문에는 없고 같은 범위의 테스트 도우미를 거쳐 참조한, 병합 머리에서 지운 제품 정의다(도우미도 병합 머리에서 지워졌을 때만 은퇴 심볼로 인정한다): {}",
            entry.finding,
            found.helped.join(", ")
        ));
    }
    notes
}

fn entry_leftovers<'a>(
    bundle: &'a Bundle,
    before: &Files,
    current: &Files,
) -> Vec<(&'a RetireEntry, Leftovers)> {
    if bundle.retire.is_empty() {
        return Vec::new();
    }
    let base_scan = scan(before);
    let base = CodeIndex::new(before);
    let head = CodeIndex::new(current);
    let integration = integration_binaries(before);
    bundle
        .retire
        .values()
        .map(|entry| {
            let reach = helpers::reach(&base_scan, &entry.subject, &integration);
            (
                entry,
                leftovers(
                    entry,
                    base_scan.test_identifiers.get(&entry.subject),
                    &base_scan,
                    &reach,
                    (&base, &head),
                ),
            )
        })
        .collect()
}

pub(super) struct Confirmations {
    pub(super) lines: BTreeMap<String, BTreeSet<String>>,
    pub(super) notes: Vec<String>,
}

pub(super) fn confirmations(bundle: &Bundle, before: &Files, current: &Files) -> Confirmations {
    let mut found = Confirmations {
        lines: BTreeMap::new(),
        notes: Vec::new(),
    };
    for (entry, leftover) in entry_leftovers(bundle, before, current) {
        found.notes.extend(entry_notes(entry, &leftover));
        found
            .lines
            .insert(entry.finding.clone(), confirm_lines(&leftover));
    }
    found
}

pub(super) fn leftover_notes(bundle: &Bundle, before: &Files, current: &Files) -> Vec<String> {
    confirmations(bundle, before, current).notes
}

#[derive(Default)]
struct HelperShapes {
    by_label: BTreeMap<String, Vec<Shape>>,
    by_shape: BTreeMap<Shape, BTreeSet<String>>,
}

impl HelperShapes {
    fn new(files: &Files) -> Self {
        let mut found = Self::default();
        for (path, bytes) in files.iter().filter(|(path, _)| in_scope(path)) {
            let Ok(file) = syn::parse_file(&String::from_utf8_lossy(bytes)) else {
                continue;
            };
            let mut definitions = Definitions::default();
            definitions.visit_file(&file);
            for (name, shapes) in definitions.names {
                found.add(format!("{path}::{name}"), shapes);
            }
        }
        found
    }

    fn new_copies<'head>(&self, head: &'head Self, shape: &Shape) -> Vec<&'head String> {
        let known = self.by_shape.get(shape);
        match shape {
            Shape::Body(_) => head
                .by_shape
                .get(shape)
                .into_iter()
                .flatten()
                .filter(|candidate| !known.is_some_and(|labels| labels.contains(*candidate)))
                .collect(),
            Shape::Opaque => Vec::new(),
        }
    }

    fn add(&mut self, label: String, shapes: Vec<Shape>) {
        for shape in &shapes {
            self.by_shape
                .entry(shape.clone())
                .or_default()
                .insert(label.clone());
        }
        self.by_label.entry(label).or_default().extend(shapes);
    }
}

struct HelperIndex<'files> {
    before: &'files Files,
    current: &'files Files,
    shapes: OnceCell<(HelperShapes, HelperShapes)>,
}

impl<'files> HelperIndex<'files> {
    fn new(before: &'files Files, current: &'files Files) -> Self {
        Self {
            before,
            current,
            shapes: OnceCell::new(),
        }
    }

    fn copies(&self, base_scan: &Scan, found: &[&Helper]) -> Vec<String> {
        let (base, head) = self.shapes.get_or_init(|| {
            (
                HelperShapes::new(self.before),
                HelperShapes::new(self.current),
            )
        });
        let mut copies = BTreeSet::new();
        for helper in found {
            let Some(file) = base_scan.module_files.get(helper.module()) else {
                continue;
            };
            let label = format!("{file}::{}", helper.name());
            for shape in base.by_label.get(&label).into_iter().flatten() {
                copies.extend(base.new_copies(head, shape).into_iter().cloned());
            }
        }
        copies.into_iter().collect()
    }
}

#[derive(Clone, Copy)]
struct Helped<'review> {
    reach: &'review Reach,
    head_scan: &'review Scan,
    index: &'review HelperIndex<'review>,
}

fn reference_problems(
    entry: &RetireEntry,
    symbol: &Symbol,
    referenced: Option<&BTreeSet<String>>,
    base_scan: &Scan,
    helped: Option<Helped<'_>>,
) -> Vec<String> {
    if referenced.is_some_and(|names| names.contains(&symbol.name)) {
        return Vec::new();
    }
    let chains = helped.map_or_else(Vec::new, |found| {
        found.reach.chains_for(base_scan, &symbol.name)
    });
    let Some(found) = helped.filter(|_| !chains.is_empty()) else {
        return vec![format!(
            "은퇴 거부({}): 기준 커밋의 테스트 코드가 {}를 참조하지 않았다",
            entry.finding,
            symbol.label()
        )];
    };
    let through = involved(&chains);
    let left = remaining(found.head_scan, &through);
    if !left.is_empty() {
        return vec![format!(
            "은퇴 거부({}): 기준 테스트가 {}를 테스트 도우미({})를 거쳐서만 참조했는데 그 도우미가 병합 머리에 남아 있다: {}",
            entry.finding,
            symbol.label(),
            chains_label(&chains),
            left.join(", ")
        )];
    }
    let copies = found.index.copies(base_scan, &through);
    if !copies.is_empty() {
        return vec![format!(
            "은퇴 거부({}): 기준 테스트가 {}를 거쳐 참조한 테스트 도우미({})와 이름만 바꾼 같은 본문의 정의가 병합 머리에 있다: {}",
            entry.finding,
            symbol.label(),
            chains_label(&chains),
            copies.join(", ")
        )];
    }
    if entry.confirm == Confirmation::Absent {
        return vec![format!(
            "은퇴 거부({}): {}를 테스트 도우미({})를 거쳐 인정하려면 {CONFIRM_KEY} 목록이 있어야 한다(초안을 다시 만들어 적는다)",
            entry.finding,
            symbol.label(),
            chains_label(&chains)
        )];
    }
    Vec::new()
}

fn symbol_problems(
    entry: &RetireEntry,
    referenced: Option<&BTreeSet<String>>,
    base_scan: &Scan,
    helped: Option<Helped<'_>>,
    indexes: (&CodeIndex, &CodeIndex),
) -> Vec<String> {
    let (base, head) = indexes;
    let mut problems = Vec::new();
    for listed in &entry.symbols {
        let SymbolEntry::Exact(symbol) = listed else {
            problems.push(format!(
                "은퇴 거부({}): 자리표시 심볼을 실제 제품 심볼로 바꿔야 한다",
                entry.finding
            ));
            continue;
        };
        problems.extend(reference_problems(
            entry, symbol, referenced, base_scan, helped,
        ));
        problems.extend(base_problems(symbol, base, base_scan));
        problems.extend(head_problems(symbol, head));
        problems.extend(renamed_problems(symbol, base, head));
    }
    problems.extend(redirect_problems(entry, indexes));
    problems
}

fn test_entry_review(
    entry: &RetireEntry,
    scans: (&Scan, &Scan),
    context: (&BTreeSet<String>, &HelperIndex<'_>),
    indexes: (&CodeIndex, &CodeIndex),
    review: &mut Review,
) {
    let (integration, helper_index) = context;
    let (base_scan, head_scan) = scans;
    if !base_scan.tests.contains_key(&entry.subject) {
        review.problems.push(format!(
            "은퇴 거부({}): 기준 커밋에 그 테스트가 없다",
            entry.finding
        ));
        return;
    }
    let referenced = base_scan.test_identifiers.get(&entry.subject);
    let reach = helpers::reach(base_scan, &entry.subject, integration);
    review.problems.extend(symbol_problems(
        entry,
        referenced,
        base_scan,
        Some(Helped {
            reach: &reach,
            head_scan,
            index: helper_index,
        }),
        indexes,
    ));
    let found = leftovers(entry, referenced, base_scan, &reach, indexes);
    review.problems.extend(leftover_problems(entry, &found));
    review.notes.extend(entry_notes(entry, &found));
}

type Bindings = BTreeSet<(String, String)>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum UseShape {
    Exact(Bindings),
    Ambiguous,
}

fn bind(prefix: &[String], ident: &syn::Ident, bound: Option<&syn::Ident>, found: &mut Bindings) {
    let name = crate::rust_names::ident(ident);
    let (path, implicit) = if name == "self" {
        (
            prefix.join("::"),
            prefix.last().cloned().unwrap_or_else(String::new),
        )
    } else {
        (
            [prefix, std::slice::from_ref(&name)].concat().join("::"),
            name,
        )
    };
    let binding = bound.map_or(implicit, crate::rust_names::ident);
    if binding != "_" {
        found.insert((path, binding));
    }
}

fn collect_bindings(
    tree: &syn::UseTree,
    prefix: &mut Vec<String>,
    found: &mut Bindings,
) -> UseShape {
    match tree {
        syn::UseTree::Path(step) => {
            prefix.push(crate::rust_names::ident(&step.ident));
            let shape = collect_bindings(&step.tree, prefix, found);
            prefix.pop();
            shape
        }
        syn::UseTree::Name(leaf) => {
            bind(prefix, &leaf.ident, None, found);
            UseShape::Exact(Bindings::new())
        }
        syn::UseTree::Rename(leaf) => {
            bind(prefix, &leaf.ident, Some(&leaf.rename), found);
            UseShape::Exact(Bindings::new())
        }
        syn::UseTree::Glob(_) => UseShape::Ambiguous,
        syn::UseTree::Group(group) => {
            for item in &group.items {
                if collect_bindings(item, prefix, found) == UseShape::Ambiguous {
                    return UseShape::Ambiguous;
                }
            }
            UseShape::Exact(Bindings::new())
        }
    }
}

pub(super) fn use_bindings(tree_text: &str) -> UseShape {
    let Ok(tree) = syn::parse_str::<syn::UseTree>(tree_text) else {
        return UseShape::Ambiguous;
    };
    let mut found = Bindings::new();
    match collect_bindings(&tree, &mut Vec::new(), &mut found) {
        UseShape::Exact(_) => UseShape::Exact(found),
        UseShape::Ambiguous => UseShape::Ambiguous,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Imports {
    Named(BTreeSet<String>),
    Unknown,
}

fn collect_names(tree: &syn::UseTree, prefix: &mut Vec<String>, found: &mut Bindings) {
    match tree {
        syn::UseTree::Path(step) => {
            prefix.push(crate::rust_names::ident(&step.ident));
            collect_names(&step.tree, prefix, found);
            prefix.pop();
        }
        syn::UseTree::Name(leaf) => bind(prefix, &leaf.ident, None, found),
        syn::UseTree::Rename(leaf) => bind(prefix, &leaf.ident, Some(&leaf.rename), found),
        syn::UseTree::Glob(_) => {}
        syn::UseTree::Group(group) => {
            for item in &group.items {
                collect_names(item, prefix, found);
            }
        }
    }
}

pub(super) fn named_bindings(tree_text: &str) -> Imports {
    let Ok(tree) = syn::parse_str::<syn::UseTree>(tree_text) else {
        return Imports::Unknown;
    };
    let mut found = Bindings::new();
    collect_names(&tree, &mut Vec::new(), &mut found);
    Imports::Named(found.into_iter().map(|(_, bound)| bound).collect())
}

fn support_location(base_scan: &Scan, subject: &str) -> Option<(String, String, String)> {
    base_scan.modules.iter().find_map(|(module, record)| {
        record
            .support
            .keys()
            .find(|(kind, name)| format!("{module}::{kind} {name}") == subject)
            .map(|(kind, name)| (module.clone(), kind.clone(), name.clone()))
    })
}

fn module_use_bindings(scan_of: &Scan, module: &str) -> UseShape {
    let mut found = Bindings::new();
    let Some(record) = scan_of.modules.get(module) else {
        return UseShape::Exact(found);
    };
    for (kind, name) in record.support.keys() {
        if kind != "use" {
            continue;
        }
        match use_bindings(name) {
            UseShape::Exact(bindings) => found.extend(bindings),
            UseShape::Ambiguous => return UseShape::Ambiguous,
        }
    }
    UseShape::Exact(found)
}

fn symbol_names(entry: &RetireEntry) -> BTreeSet<&str> {
    entry
        .symbols
        .iter()
        .filter_map(|listed| match listed {
            SymbolEntry::Exact(symbol) => Some(symbol.name.as_str()),
            SymbolEntry::Placeholder => None,
        })
        .collect()
}

fn use_line_problems(
    entry: &RetireEntry,
    tree: &str,
    module: &str,
    head_scan: &Scan,
) -> Vec<String> {
    let (UseShape::Exact(old), UseShape::Exact(now)) =
        (use_bindings(tree), module_use_bindings(head_scan, module))
    else {
        return vec![format!(
            "은퇴 거부({}): 글롭이거나 구문 분석할 수 없는 use 줄이라 판정이 애매하다",
            entry.finding
        )];
    };
    let deleted = symbol_names(entry);
    let changed: Vec<String> = old
        .difference(&now)
        .filter(|(_, name)| !deleted.contains(name.as_str()))
        .map(|(path, name)| format!("{path} as {name}"))
        .collect();
    if changed.is_empty() {
        Vec::new()
    } else {
        vec![format!(
            "은퇴 거부({}): use 줄에서 지운 제품 심볼이 아닌 이름이 빠지거나 바뀌었다: {}",
            entry.finding,
            changed.join(", ")
        )]
    }
}

fn support_entry_problems(
    entry: &RetireEntry,
    scans: (&Scan, &Scan),
    indexes: (&CodeIndex, &CodeIndex),
) -> Vec<String> {
    let (base_scan, head_scan) = scans;
    let Some((module, kind, name)) = support_location(base_scan, &entry.subject) else {
        return vec![format!(
            "은퇴 거부({}): 기준 커밋에 그 지원 코드가 없다",
            entry.finding
        )];
    };
    let mut problems = symbol_problems(
        entry,
        base_scan.support_identifiers.get(&entry.subject),
        base_scan,
        None,
        indexes,
    );
    if kind == "use" {
        problems.extend(use_line_problems(entry, &name, &module, head_scan));
    }
    problems
}

#[derive(Default)]
pub(super) struct Review {
    pub(super) problems: Vec<String>,
    pub(super) notes: Vec<String>,
}

pub(super) fn review(bundle: &Bundle, before: &Files, current: &Files) -> Review {
    let mut review = Review::default();
    if bundle.retire.is_empty() && bundle.retire_support.is_empty() {
        return review;
    }
    let base_scan = scan(before);
    let head_scan = scan(current);
    let base = CodeIndex::new(before);
    let head = CodeIndex::new(current);
    let integration = integration_binaries(before);
    let helper_index = HelperIndex::new(before, current);
    for entry in bundle.retire.values() {
        test_entry_review(
            entry,
            (&base_scan, &head_scan),
            (&integration, &helper_index),
            (&base, &head),
            &mut review,
        );
    }
    for entry in bundle.retire_support.values() {
        review.problems.extend(support_entry_problems(
            entry,
            (&base_scan, &head_scan),
            (&base, &head),
        ));
    }
    review
}

fn replacement_use_allowed(bundle: &Bundle, module: &str, shadow: &str, base_scan: &Scan) -> bool {
    let prefix = format!("{module}::use ");
    let Some(UseShape::Exact(introduced)) = shadow.strip_prefix(prefix.as_str()).map(use_bindings)
    else {
        return false;
    };
    let replaced: Vec<&RetireEntry> = bundle
        .retire_support
        .values()
        .filter(|entry| entry.subject.starts_with(&prefix))
        .collect();
    let mut old = Bindings::new();
    let mut deleted = BTreeSet::new();
    for entry in &replaced {
        let Some(UseShape::Exact(bindings)) = entry.subject.strip_prefix(&prefix).map(use_bindings)
        else {
            return false;
        };
        old.extend(bindings);
        deleted.extend(symbol_names(entry));
    }
    let old_names: BTreeSet<&str> = old.iter().map(|(_, name)| name.as_str()).collect();
    let existing = base_scan
        .modules
        .get(module)
        .map(|record| &record.identifiers);
    let nested = format!("{module}::");
    let has_children = base_scan.modules.keys().any(|key| {
        key != module
            && (key.starts_with(&nested) || (module.ends_with(' ') && key.starts_with(module)))
    });
    let adds_names = introduced
        .iter()
        .any(|(_, name)| !old_names.contains(name.as_str()));
    !replaced.is_empty()
        && (!has_children || !adds_names)
        && introduced.iter().all(|(path, name)| {
            name.is_ascii()
                && if old_names.contains(name.as_str()) {
                    old.contains(&(path.clone(), name.clone())) && !deleted.contains(name.as_str())
                } else {
                    !existing.is_some_and(|names| names.contains(name))
                }
        })
}

fn integration_binaries(files: &Files) -> BTreeSet<String> {
    crate_roots(files)
        .into_iter()
        .filter(|root| integration_file(files, &root.file))
        .map(|root| root.binary)
        .collect()
}

fn support_scope_retired(
    module: &str,
    base_tests: &BTreeSet<&str>,
    retired: &BTreeSet<&str>,
    integration: &BTreeSet<String>,
) -> bool {
    let Some((binary, _)) = module.split_once(' ') else {
        return false;
    };
    scope_prefix(module, base_tests, integration).is_some_and(|prefix| {
        base_tests
            .iter()
            .filter(|test| test_under(test, binary, &prefix))
            .all(|test| retired.contains(*test))
    })
}

fn collateral_support_modules(
    bundle: &Bundle,
    before: &Files,
    findings: &Findings,
) -> BTreeSet<String> {
    let removed_modules: BTreeSet<&str> = findings
        .iter()
        .filter(|finding| match finding.rule {
            Rule::SupportRemoved(_) => true,
            Rule::Removed(_)
            | Rule::Modified(_)
            | Rule::NotListed(_)
            | Rule::CountDecreased { .. }
            | Rule::Unreachable(_)
            | Rule::SupportModified(_)
            | Rule::Shadowing(_) => false,
        })
        .map(|finding| finding.path.as_str())
        .collect();
    if removed_modules.is_empty() {
        return BTreeSet::new();
    }
    let base_scan = scan(before);
    let base_tests: BTreeSet<&str> = base_scan.tests.keys().map(String::as_str).collect();
    let retired: BTreeSet<&str> = bundle
        .retire
        .values()
        .map(|entry| entry.subject.as_str())
        .collect();
    let integration = integration_binaries(before);
    removed_modules
        .into_iter()
        .filter(|module| support_scope_retired(module, &base_tests, &retired, &integration))
        .map(String::from)
        .collect()
}

pub(super) fn implicit_allowances(
    bundle: &Bundle,
    before: &Files,
    findings: &Findings,
) -> BTreeSet<String> {
    if bundle.retire.is_empty() && bundle.retire_support.is_empty() {
        return BTreeSet::new();
    }
    let base_scan = scan(before);
    let retired: BTreeSet<&str> = bundle
        .retire
        .values()
        .map(|entry| entry.subject.as_str())
        .collect();
    let collateral = collateral_support_modules(bundle, before, findings);
    findings
        .iter()
        .filter(|finding| match &finding.rule {
            Rule::NotListed(name) => retired.contains(name.as_str()),
            Rule::CountDecreased {
                base: expected,
                current: listed,
            } => expected.saturating_sub(*listed) <= bundle.retire.len(),
            Rule::SupportRemoved(_) => collateral.contains(&finding.path),
            Rule::Shadowing(shadow) => {
                replacement_use_allowed(bundle, &finding.path, shadow, &base_scan)
            }
            Rule::Removed(_)
            | Rule::Modified(_)
            | Rule::Unreachable(_)
            | Rule::SupportModified(_) => false,
        })
        .map(|finding| finding.rule.to_string())
        .collect()
}
