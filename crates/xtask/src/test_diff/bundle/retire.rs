use std::collections::{BTreeMap, BTreeSet};

use proc_macro2::{Delimiter, TokenStream, TokenTree};
use quote::ToTokens;
use syn::visit::Visit;
use syn::visit_mut::VisitMut;

use crate::check_support::Finding;
use crate::test_diff::crates::crate_roots;
use crate::test_diff::modules::Scan;
use crate::test_diff::{Files, Rule, in_scope, scan};

use super::parse::{Bundle, RetireEntry, Symbol, SymbolEntry};

type Findings = BTreeSet<Finding<Rule>>;

const TESTKIT_PREFIX: &str = "crates/testkit/";
const TEST_DIRECTORIES: [&str; 2] = ["tests", "benches"];
const MODULE_FILE: &str = "mod.rs";
const SYNTHESIS_MACROS: [&str; 2] = ["include", "concat_idents"];
const SYNTHESIS_SUFFIX: &str = "paste";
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Region {
    Product,
    Testing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Synthesis {
    Absent,
    Present,
}

#[derive(Debug, Clone)]
enum FileCode {
    Parsed {
        identifiers: BTreeSet<String>,
        definitions: BTreeSet<String>,
        synthesis: Synthesis,
    },
    Unparsed,
}

struct CodeIndex {
    product: BTreeMap<String, FileCode>,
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

#[derive(Default)]
struct Definitions {
    names: BTreeSet<String>,
}

impl Definitions {
    fn add(&mut self, ident: &syn::Ident) {
        self.names.insert(crate::rust_names::ident(ident));
    }
}

impl<'ast> Visit<'ast> for Definitions {
    fn visit_item_fn(&mut self, i: &'ast syn::ItemFn) {
        self.add(&i.sig.ident);
        syn::visit::visit_item_fn(self, i);
    }
    fn visit_item_struct(&mut self, i: &'ast syn::ItemStruct) {
        self.add(&i.ident);
        syn::visit::visit_item_struct(self, i);
    }
    fn visit_item_enum(&mut self, i: &'ast syn::ItemEnum) {
        self.add(&i.ident);
        syn::visit::visit_item_enum(self, i);
    }
    fn visit_item_union(&mut self, i: &'ast syn::ItemUnion) {
        self.add(&i.ident);
        syn::visit::visit_item_union(self, i);
    }
    fn visit_item_trait(&mut self, i: &'ast syn::ItemTrait) {
        self.add(&i.ident);
        syn::visit::visit_item_trait(self, i);
    }
    fn visit_item_trait_alias(&mut self, i: &'ast syn::ItemTraitAlias) {
        self.add(&i.ident);
        syn::visit::visit_item_trait_alias(self, i);
    }
    fn visit_item_type(&mut self, i: &'ast syn::ItemType) {
        self.add(&i.ident);
        syn::visit::visit_item_type(self, i);
    }
    fn visit_item_const(&mut self, i: &'ast syn::ItemConst) {
        self.add(&i.ident);
        syn::visit::visit_item_const(self, i);
    }
    fn visit_item_static(&mut self, i: &'ast syn::ItemStatic) {
        self.add(&i.ident);
        syn::visit::visit_item_static(self, i);
    }
    fn visit_item_mod(&mut self, i: &'ast syn::ItemMod) {
        self.add(&i.ident);
        syn::visit::visit_item_mod(self, i);
    }
    fn visit_impl_item_fn(&mut self, i: &'ast syn::ImplItemFn) {
        self.add(&i.sig.ident);
        syn::visit::visit_impl_item_fn(self, i);
    }
    fn visit_impl_item_const(&mut self, i: &'ast syn::ImplItemConst) {
        self.add(&i.ident);
        syn::visit::visit_impl_item_const(self, i);
    }
    fn visit_impl_item_type(&mut self, i: &'ast syn::ImplItemType) {
        self.add(&i.ident);
        syn::visit::visit_impl_item_type(self, i);
    }
    fn visit_trait_item_fn(&mut self, i: &'ast syn::TraitItemFn) {
        self.add(&i.sig.ident);
        syn::visit::visit_trait_item_fn(self, i);
    }
    fn visit_trait_item_const(&mut self, i: &'ast syn::TraitItemConst) {
        self.add(&i.ident);
        syn::visit::visit_trait_item_const(self, i);
    }
    fn visit_trait_item_type(&mut self, i: &'ast syn::TraitItemType) {
        self.add(&i.ident);
        syn::visit::visit_trait_item_type(self, i);
    }
}

fn synthesizing(name: &str) -> bool {
    SYNTHESIS_MACROS.contains(&name) || name.ends_with(SYNTHESIS_SUFFIX)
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

fn file_code(source: &str) -> FileCode {
    let Ok(mut file) = syn::parse_file(source) else {
        return FileCode::Unparsed;
    };
    StripTests.visit_file_mut(&mut file);
    let mut definitions = Definitions::default();
    definitions.visit_file(&file);
    let mut identifiers = BTreeSet::new();
    let mut synthesis = Synthesis::Absent;
    collect_identifiers(file.to_token_stream(), &mut identifiers, &mut synthesis);
    FileCode::Parsed {
        identifiers,
        definitions: definitions.names,
        synthesis,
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

struct ModuleDeclarations {
    found: Vec<(String, Region)>,
}

impl ModuleDeclarations {
    fn walk(&mut self, items: &[syn::Item], directory: &str, region: Region) {
        for item in items {
            let syn::Item::Mod(module) = item else {
                continue;
            };
            let name = crate::rust_names::ident(&module.ident);
            let inner = if region == Region::Testing {
                Region::Testing
            } else {
                region_of(module.to_token_stream())
            };
            match &module.content {
                Some((_, nested)) => self.walk(nested, &format!("{directory}/{name}"), inner),
                None => self.found.push((format!("{directory}/{name}"), inner)),
            }
        }
    }
}

fn test_only_files(files: &Files) -> BTreeSet<String> {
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
    loop {
        let mut added = Vec::new();
        for (path, parsed) in &sources {
            let region = if testing.contains(*path) {
                Region::Testing
            } else {
                Region::Product
            };
            let mut declarations = ModuleDeclarations { found: Vec::new() };
            declarations.walk(&parsed.items, &child_directory(path, &roots), region);
            added.extend(
                declarations
                    .found
                    .into_iter()
                    .filter(|(_, found_region)| *found_region == Region::Testing)
                    .flat_map(|(stem, _)| [format!("{stem}.rs"), format!("{stem}/{MODULE_FILE}")])
                    .filter(|candidate| {
                        files.contains_key(candidate) && !testing.contains(candidate)
                    }),
            );
        }
        if added.is_empty() {
            return testing;
        }
        testing.extend(added);
    }
}

impl CodeIndex {
    fn new(files: &Files) -> Self {
        let testing = test_only_files(files);
        let product = files
            .iter()
            .filter(|(path, _)| in_scope(path) && !testing.contains(*path))
            .map(|(path, bytes)| (path.clone(), file_code(&String::from_utf8_lossy(bytes))))
            .collect();
        Self { product }
    }
}

fn defines(code: &FileCode, name: &str) -> bool {
    match code {
        FileCode::Parsed { definitions, .. } => definitions.contains(name),
        FileCode::Unparsed => false,
    }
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
            if !definitions.contains(&symbol.name) {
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
    let shadowed = base_scan.modules.values().any(|record| {
        record.testing
            && record.support.keys().any(|(kind, name)| {
                DEFINITION_KINDS.contains(&kind.as_str()) && *name == symbol.name
            })
    });
    if shadowed {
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

fn entry_problems(
    entry: &RetireEntry,
    base_scan: &Scan,
    indexes: (&CodeIndex, &CodeIndex),
) -> Vec<String> {
    let (base, head) = indexes;
    let mut problems = Vec::new();
    let Some(referenced) = base_scan
        .tests
        .contains_key(&entry.test)
        .then(|| base_scan.test_identifiers.get(&entry.test))
    else {
        return vec![format!(
            "은퇴 거부({}): 기준 커밋에 그 테스트가 없다",
            entry.finding
        )];
    };
    for listed in &entry.symbols {
        let SymbolEntry::Exact(symbol) = listed else {
            problems.push(format!(
                "은퇴 거부({}): 자리표시 심볼을 실제 제품 심볼로 바꿔야 한다",
                entry.finding
            ));
            continue;
        };
        if !referenced.is_some_and(|names| names.contains(&symbol.name)) {
            problems.push(format!(
                "은퇴 거부({}): 기준 커밋의 테스트 본문이 {}를 참조하지 않았다",
                entry.finding,
                symbol.label()
            ));
        }
        problems.extend(base_problems(symbol, base, base_scan));
        problems.extend(head_problems(symbol, head));
    }
    problems
}

pub(super) fn verify(bundle: &Bundle, before: &Files, current: &Files) -> Vec<String> {
    if bundle.retire.is_empty() {
        return Vec::new();
    }
    let base_scan = scan(before);
    let base = CodeIndex::new(before);
    let head = CodeIndex::new(current);
    bundle
        .retire
        .values()
        .flat_map(|entry| entry_problems(entry, &base_scan, (&base, &head)))
        .collect()
}

fn integration_binaries(files: &Files) -> BTreeSet<String> {
    crate_roots(files)
        .into_iter()
        .filter(|root| integration_file(files, &root.file))
        .map(|root| root.binary)
        .collect()
}

fn test_under(test: &str, binary: &str, prefix: &str) -> bool {
    test.split_once(' ').is_some_and(|(owner, path)| {
        owner == binary && (prefix.is_empty() || path.starts_with(&format!("{prefix}::")))
    })
}

fn support_scope_retired(
    module: &str,
    base_tests: &BTreeSet<&str>,
    retired: &BTreeSet<&str>,
    integration: &BTreeSet<String>,
) -> bool {
    let Some((binary, path)) = module.split_once(' ') else {
        return false;
    };
    let segments: Vec<&str> = path.split("::").filter(|part| !part.is_empty()).collect();
    let lowest = usize::from(!integration.contains(binary));
    for depth in (lowest..=segments.len()).rev() {
        let prefix = segments
            .get(..depth)
            .map_or_else(String::new, |parts| parts.join("::"));
        let scoped: Vec<&&str> = base_tests
            .iter()
            .filter(|test| test_under(test, binary, &prefix))
            .collect();
        if !scoped.is_empty() {
            return scoped.iter().all(|test| retired.contains(**test));
        }
    }
    false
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
        .map(|entry| entry.test.as_str())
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
    if bundle.retire.is_empty() {
        return BTreeSet::new();
    }
    let retired: BTreeSet<&str> = bundle
        .retire
        .values()
        .map(|entry| entry.test.as_str())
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
            Rule::Removed(_)
            | Rule::Modified(_)
            | Rule::Unreachable(_)
            | Rule::SupportModified(_)
            | Rule::Shadowing(_) => false,
        })
        .map(|finding| finding.rule.to_string())
        .collect()
}
