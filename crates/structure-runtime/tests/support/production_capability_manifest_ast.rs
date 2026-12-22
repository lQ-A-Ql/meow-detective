use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

use syn::{visit::Visit, Expr, Item, Lit, Pat};

pub(super) fn read(root: &Path, relative: &str) -> syn::File {
    let source = std::fs::read_to_string(root.join(relative))
        .unwrap_or_else(|error| panic!("read owning Rust source {relative}: {error}"));
    syn::parse_file(&source).unwrap_or_else(|error| panic!("{relative}: {error}"))
}

pub(super) fn enum_variants(file: &syn::File, name: &str) -> BTreeSet<String> {
    file.items
        .iter()
        .find_map(|item| match item {
            Item::Enum(value) if value.ident == name => Some(
                value
                    .variants
                    .iter()
                    .map(|variant| variant.ident.to_string())
                    .collect(),
            ),
            _ => None,
        })
        .unwrap_or_else(|| panic!("missing enum {name}"))
}

pub(super) fn constants(file: &syn::File) -> BTreeMap<String, String> {
    file.items
        .iter()
        .filter_map(|item| {
            let Item::Const(value) = item else {
                return None;
            };
            literal(&value.expr, &BTreeMap::new()).map(|text| (value.ident.to_string(), text))
        })
        .collect()
}

pub(super) fn literal(expr: &Expr, constants: &BTreeMap<String, String>) -> Option<String> {
    match expr {
        Expr::Lit(value) => match &value.lit {
            Lit::Str(value) => Some(value.value()),
            _ => None,
        },
        Expr::Path(value) if value.path.segments.len() == 1 => constants
            .get(&value.path.segments[0].ident.to_string())
            .cloned(),
        Expr::Reference(value) => literal(&value.expr, constants),
        Expr::Paren(value) => literal(&value.expr, constants),
        _ => None,
    }
}

fn named_function<'a>(file: &'a syn::File, name: &str) -> &'a syn::ItemFn {
    file.items
        .iter()
        .find_map(|item| match item {
            Item::Fn(value) if value.sig.ident == name => Some(value),
            _ => None,
        })
        .unwrap_or_else(|| panic!("missing function {name}"))
}

pub(super) fn capability_keys(file: &syn::File, name: &str) -> BTreeSet<String> {
    let item = file
        .items
        .iter()
        .find_map(|item| match item {
            Item::Const(value) if value.ident == name => Some(value),
            _ => None,
        })
        .unwrap_or_else(|| panic!("missing capability registry {name}"));
    let expression = match item.expr.as_ref() {
        Expr::Reference(reference) => reference.expr.as_ref(),
        other => other,
    };
    let Expr::Array(array) = expression else {
        panic!("capability registry must remain an array")
    };
    let constants = constants(file);
    array
        .elems
        .iter()
        .map(|entry| {
            let Expr::Call(call) = entry else {
                panic!("unknown capability registration expression")
            };
            literal(
                call.args.first().expect("registered capability key"),
                &constants,
            )
            .expect("capability key must resolve to its declared string")
        })
        .collect()
}

pub(super) fn match_keys(file: &syn::File, function: &str) -> BTreeSet<String> {
    #[derive(Default)]
    struct Patterns(BTreeSet<String>);
    impl<'ast> Visit<'ast> for Patterns {
        fn visit_pat(&mut self, pattern: &'ast Pat) {
            if let Pat::Path(path) = pattern {
                self.0
                    .insert(path.path.segments.last().unwrap().ident.to_string());
            }
            syn::visit::visit_pat(self, pattern);
        }
    }
    let mut patterns = Patterns::default();
    patterns.visit_block(&named_function(file, function).block);
    patterns.0
}

pub(super) fn registration_calls(file: &syn::File) -> BTreeSet<String> {
    #[derive(Default)]
    struct Registrations(BTreeSet<String>);
    impl<'ast> Visit<'ast> for Registrations {
        fn visit_expr_call(&mut self, call: &'ast syn::ExprCall) {
            if let Expr::Path(path) = call.func.as_ref() {
                let name = path.path.segments.last().unwrap().ident.to_string();
                if name.starts_with("register_") || name == "registered_registry" {
                    self.0.insert(name);
                }
            }
            syn::visit::visit_expr_call(self, call);
        }
    }
    let mut registrations = Registrations::default();
    registrations.visit_file(file);
    registrations.0
}

pub(super) fn registered_loop_kinds(file: &syn::File, function: &str) -> BTreeSet<String> {
    #[derive(Default)]
    struct LoopKinds(BTreeSet<String>);
    impl<'ast> Visit<'ast> for LoopKinds {
        fn visit_expr_for_loop(&mut self, item: &'ast syn::ExprForLoop) {
            if let Expr::Array(array) = item.expr.as_ref() {
                for value in &array.elems {
                    let Expr::Path(path) = value else {
                        panic!("registered input kind must be an explicit enum variant")
                    };
                    self.0
                        .insert(path.path.segments.last().unwrap().ident.to_string());
                }
            }
            syn::visit::visit_expr_for_loop(self, item);
        }
    }
    let mut kinds = LoopKinds::default();
    kinds.visit_block(&named_function(file, function).block);
    kinds.0
}

pub(super) fn match_string_values(
    file: &syn::File,
    function: &str,
    constants: &BTreeMap<String, String>,
) -> BTreeMap<String, String> {
    let Some(syn::Stmt::Expr(Expr::Match(dispatch), _)) =
        named_function(file, function).block.stmts.last()
    else {
        panic!("registered operation IDs require the actual enum match")
    };
    dispatch
        .arms
        .iter()
        .filter_map(|arm| {
            let Pat::Path(path) = &arm.pat else {
                return None;
            };
            Some((
                path.path.segments.last().unwrap().ident.to_string(),
                literal(&arm.body, constants).expect("registered operation literal or constant"),
            ))
        })
        .collect()
}

pub(super) fn native_extractor_keys(file: &syn::File) -> BTreeSet<String> {
    use syn::parse::Parser;
    #[derive(Default)]
    struct NativeExtractors(BTreeSet<String>);
    impl<'ast> Visit<'ast> for NativeExtractors {
        fn visit_expr_path(&mut self, path: &'ast syn::ExprPath) {
            let name = path.path.segments.last().unwrap().ident.to_string();
            if name.ends_with("Extractor") {
                self.0.insert(name);
            }
        }
        fn visit_expr_macro(&mut self, expression: &'ast syn::ExprMacro) {
            if expression.mac.path.is_ident("vec") {
                let entries = syn::punctuated::Punctuated::<Expr, syn::Token![,]>::parse_terminated
                    .parse2(expression.mac.tokens.clone())
                    .expect("Rust vec expressions");
                let mut nested = NativeExtractors::default();
                for entry in &entries {
                    nested.visit_expr(entry);
                }
                self.0.extend(nested.0);
            }
        }
    }
    let function = named_function(file, "extractors_for");
    let Some(syn::Stmt::Expr(Expr::Match(dispatch), _)) = function.block.stmts.last() else {
        panic!("Windows native registration requires its actual category match")
    };
    let mut keys = BTreeSet::new();
    for arm in &dispatch.arms {
        let Pat::Lit(category) = &arm.pat else {
            continue;
        };
        let Lit::Str(category) = &category.lit else {
            panic!("native category string")
        };
        let mut extractors = NativeExtractors::default();
        extractors.visit_expr(&arm.body);
        for extractor in extractors.0 {
            keys.insert(format!("{}/{extractor}", category.value()));
        }
    }
    keys
}

pub(super) fn reader_constructors(file: &syn::File) -> BTreeSet<String> {
    #[derive(Default)]
    struct Readers(BTreeSet<String>);
    impl<'ast> Visit<'ast> for Readers {
        fn visit_expr_call(&mut self, call: &'ast syn::ExprCall) {
            if let Expr::Path(path) = call.func.as_ref() {
                let segments = path
                    .path
                    .segments
                    .iter()
                    .map(|segment| segment.ident.to_string())
                    .collect::<Vec<_>>();
                if segments.len() >= 2
                    && matches!(
                        segments.last().unwrap().as_str(),
                        "open" | "from_reader" | "from_reader_metered"
                    )
                    && segments[segments.len() - 2].ends_with("Reader")
                {
                    self.0.insert(segments[..segments.len() - 1].join("::"));
                }
            }
            syn::visit::visit_expr_call(self, call);
        }
    }
    let mut readers = Readers::default();
    readers.visit_file(file);
    readers.0
}

pub(super) fn extractor_identity(file: &syn::File, extractor: &str) -> String {
    for item in &file.items {
        let Item::Impl(item) = item else { continue };
        let syn::Type::Path(owner) = item.self_ty.as_ref() else {
            continue;
        };
        if owner.path.segments.last().unwrap().ident != extractor {
            continue;
        }
        for member in &item.items {
            let syn::ImplItem::Fn(method) = member else {
                continue;
            };
            if method.sig.ident == "id" {
                let Some(syn::Stmt::Expr(expression, _)) = method.block.stmts.last() else {
                    panic!("native extractor identity must return its actual ID")
                };
                return literal(expression, &constants(file)).expect("native extractor ID");
            }
        }
    }
    panic!("extractor {extractor} has no actual identity");
}

pub(super) fn native_prefixes(file: &syn::File) -> BTreeMap<String, String> {
    for item in &file.items {
        let Item::Impl(item) = item else { continue };
        for member in &item.items {
            let syn::ImplItem::Fn(method) = member else {
                continue;
            };
            if method.sig.ident != "producer_prefix" {
                continue;
            }
            let Some(syn::Stmt::Expr(Expr::Match(dispatch), _)) = method.block.stmts.last() else {
                panic!("native producer prefix match")
            };
            return dispatch
                .arms
                .iter()
                .filter_map(|arm| {
                    let Pat::Lit(key) = &arm.pat else { return None };
                    let Lit::Str(key) = &key.lit else {
                        panic!("producer capability string")
                    };
                    Some((
                        key.value(),
                        literal(&arm.body, &constants(file)).expect("producer prefix"),
                    ))
                })
                .collect();
        }
    }
    panic!("missing native producer prefix dispatch");
}

pub(super) fn is_emitted_producer(value: &str) -> bool {
    value.starts_with("registry.") && value.ends_with(".v1")
        || [
            "linux.",
            "browser.",
            "email.",
            "evtx.",
            "image.metadata.",
            "android.",
        ]
        .iter()
        .any(|prefix| value.starts_with(prefix))
            && !value.ends_with('.')
}

pub(super) fn emitted_producers(root: &Path) -> BTreeSet<String> {
    struct Producers<'a> {
        constants: &'a BTreeMap<String, String>,
        ids: BTreeSet<String>,
        locals: BTreeMap<String, Expr>,
    }
    impl Producers<'_> {
        fn observe(&mut self, expression: &Expr) {
            self.observe_inner(expression, &mut BTreeSet::new());
        }

        fn observe_inner(&mut self, expression: &Expr, visited: &mut BTreeSet<String>) {
            if let Some(value) = literal(expression, self.constants) {
                if is_emitted_producer(&value) {
                    self.ids.insert(value);
                }
                return;
            }
            match expression {
                Expr::Path(path) if path.path.segments.len() == 1 => {
                    let name = path.path.segments[0].ident.to_string();
                    if visited.insert(name.clone()) {
                        if let Some(local) = self.locals.get(&name).cloned() {
                            self.observe_inner(&local, visited);
                        }
                    }
                }
                Expr::If(value) => {
                    if let Some(syn::Stmt::Expr(result, _)) = value.then_branch.stmts.last() {
                        self.observe_inner(result, visited);
                    }
                    if let Some((_, else_branch)) = &value.else_branch {
                        self.observe_inner(else_branch, visited);
                    }
                }
                Expr::Match(value) => {
                    for arm in &value.arms {
                        self.observe_inner(&arm.body, visited);
                    }
                }
                Expr::Block(value) => {
                    if let Some(syn::Stmt::Expr(result, _)) = value.block.stmts.last() {
                        self.observe_inner(result, visited);
                    }
                }
                Expr::Reference(value) => self.observe_inner(&value.expr, visited),
                Expr::Paren(value) => self.observe_inner(&value.expr, visited),
                Expr::Group(value) => self.observe_inner(&value.expr, visited),
                _ => {}
            }
        }

        fn visit_function(&mut self, block: &syn::Block) {
            let locals = block
                .stmts
                .iter()
                .filter_map(|statement| {
                    let syn::Stmt::Local(local) = statement else {
                        return None;
                    };
                    let syn::Pat::Ident(pattern) = &local.pat else {
                        return None;
                    };
                    local
                        .init
                        .as_ref()
                        .map(|init| (pattern.ident.to_string(), (*init.expr).clone()))
                })
                .collect();
            let previous = std::mem::replace(&mut self.locals, locals);
            syn::visit::visit_block(self, block);
            self.locals = previous;
        }
    }
    impl<'ast> Visit<'ast> for Producers<'_> {
        fn visit_item_fn(&mut self, function: &'ast syn::ItemFn) {
            self.visit_function(&function.block);
        }

        fn visit_impl_item_fn(&mut self, function: &'ast syn::ImplItemFn) {
            self.visit_function(&function.block);
        }

        fn visit_expr_macro(&mut self, expression: &'ast syn::ExprMacro) {
            use syn::parse::Parser;
            if expression.mac.path.is_ident("vec") {
                let elements =
                    syn::punctuated::Punctuated::<Expr, syn::Token![,]>::parse_terminated
                        .parse2(expression.mac.tokens.clone())
                        .expect("Rust vec! expressions");
                for element in &elements {
                    self.visit_expr(element);
                }
            } else {
                syn::visit::visit_expr_macro(self, expression);
            }
        }

        fn visit_expr_call(&mut self, call: &'ast syn::ExprCall) {
            let function = match call.func.as_ref() {
                Expr::Path(path) => path.path.segments.last().unwrap().ident.to_string(),
                _ => String::new(),
            };
            match function.as_str() {
                "make_artifact" => self.observe(&call.args[4]),
                "make_timeline_event" => self.observe(&call.args[6]),
                _ => {
                    for argument in &call.args {
                        self.observe(argument);
                    }
                }
            }
            syn::visit::visit_expr_call(self, call);
        }
    }
    let mut files = Vec::new();
    rust_files(
        &root.join("crates/analysis-core/src/analysis_service/extraction"),
        &mut files,
    );
    files.retain(|path| !path.components().any(|part| part.as_os_str() == "summary"));
    let mut ids = BTreeSet::new();
    for path in files {
        let file = syn::parse_file(&std::fs::read_to_string(&path).unwrap()).unwrap();
        let constants = constants(&file);
        let mut producers = Producers {
            constants: &constants,
            ids: BTreeSet::new(),
            locals: BTreeMap::new(),
        };
        producers.visit_file(&file);
        ids.extend(producers.ids);
    }
    let android = read(
        root,
        "crates/analysis-core/src/analysis_service/android/records.rs",
    );
    ids.insert(
        constants(&android)
            .remove("PARSER")
            .expect("native Android producer"),
    );
    ids
}

fn rust_files(directory: &Path, files: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(directory).unwrap() {
        let entry = entry.unwrap();
        if entry.file_type().unwrap().is_dir() {
            rust_files(&entry.path(), files);
        } else if entry.path().extension().is_some_and(|value| value == "rs") {
            files.push(entry.path());
        }
    }
}
