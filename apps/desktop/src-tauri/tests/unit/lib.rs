use std::collections::HashSet;
use std::fs;
use std::path::Path;

use syn::{parse::Parser, punctuated::Punctuated, visit::Visit, Token};

pub(crate) mod source_fixture;

#[cfg(feature = "emulation")]
mod emulation_integration;
mod extension_commands;
#[cfg(feature = "mount")]
mod mount_registry;
#[path = "../../../../../crates/app-services/tests/support/unified_import_fixture.rs"]
pub(crate) mod unified_import;

#[cfg(windows)]
#[link(name = "windows-test-manifest", kind = "static")]
// SAFETY: The block declares no foreign functions; it only links the dedicated
// non-elevated Common Controls v6 manifest into this unit-test harness.
unsafe extern "C" {}

#[test]
fn every_tauri_command_is_registered_in_invoke_handler() {
    let defined = collect_command_function_names();
    let registered = collect_registered_command_names();
    let missing: Vec<_> = defined.difference(&registered).collect();
    assert!(
        missing.is_empty(),
        "#[tauri::command] functions missing from invoke_handler: {:?}",
        missing
    );
}

fn collect_command_function_names() -> HashSet<String> {
    let mut names = HashSet::new();
    read_commands_dir(Path::new("src/commands"), &mut names);
    names
}

fn read_commands_dir(dir: &Path, names: &mut HashSet<String>) {
    for entry in fs::read_dir(dir).expect("commands directory") {
        let entry = entry.expect("directory entry");
        let path = entry.path();
        if path.is_dir() {
            read_commands_dir(&path, names);
        } else if path.extension().and_then(|s| s.to_str()) == Some("rs") {
            let text = fs::read_to_string(&path).expect("command source");
            collect_from_source(&text, names);
        }
    }
}

fn collect_from_source(text: &str, names: &mut HashSet<String>) {
    struct Commands<'names>(&'names mut HashSet<String>);

    impl<'ast> Visit<'ast> for Commands<'_> {
        fn visit_item_fn(&mut self, function: &'ast syn::ItemFn) {
            if function.attrs.iter().any(|attribute| {
                attribute
                    .path()
                    .segments
                    .iter()
                    .map(|segment| segment.ident.to_string())
                    .eq(["tauri", "command"])
            }) {
                self.0.insert(function.sig.ident.to_string());
            }
            syn::visit::visit_item_fn(self, function);
        }

        fn visit_macro(&mut self, invocation: &'ast syn::Macro) {
            if invocation.path.is_ident("paged_summary") {
                let arguments = Punctuated::<syn::Ident, Token![,]>::parse_terminated
                    .parse2(invocation.tokens.clone())
                    .expect("paged summary command arguments");
                assert_eq!(arguments.len(), 3);
                self.0.insert(arguments.first().unwrap().to_string());
            }
            syn::visit::visit_macro(self, invocation);
        }
    }

    Commands(names).visit_file(&syn::parse_file(text).expect("command Rust syntax"));
}

fn collect_registered_command_names() -> HashSet<String> {
    #[derive(Default)]
    struct Handler {
        names: HashSet<String>,
        count: usize,
    }

    impl<'ast> Visit<'ast> for Handler {
        fn visit_macro(&mut self, invocation: &'ast syn::Macro) {
            if invocation
                .path
                .segments
                .iter()
                .map(|segment| segment.ident.to_string())
                .eq(["tauri", "generate_handler"])
            {
                self.count += 1;
                let paths = Punctuated::<syn::Path, Token![,]>::parse_terminated
                    .parse2(invocation.tokens.clone())
                    .expect("registered command paths");
                self.names.extend(
                    paths
                        .into_iter()
                        .map(|path| path.segments.last().unwrap().ident.to_string()),
                );
            }
            syn::visit::visit_macro(self, invocation);
        }

        fn visit_item_macro(&mut self, item: &'ast syn::ItemMacro) {
            if item.mac.path.is_ident("macro_rules")
                && item
                    .ident
                    .as_ref()
                    .is_some_and(|name| name == "desktop_command_handler")
            {
                let arms = item
                    .mac
                    .parse_body_with(Punctuated::<syn::Arm, Token![;]>::parse_terminated)
                    .expect("desktop command handler expansion");
                assert_eq!(arms.len(), 1);
                let arm = arms.first().unwrap();
                assert!(matches!(&arm.pat, syn::Pat::Tuple(pattern) if pattern.elems.is_empty()));
                syn::visit::visit_expr(self, &arm.body);
            }
            syn::visit::visit_item_macro(self, item);
        }
    }

    let source = fs::read_to_string("src/command_handler.rs").expect("desktop command handler");
    let mut handler = Handler::default();
    handler.visit_file(&syn::parse_file(&source).expect("handler Rust syntax"));
    assert_eq!(handler.count, 1);
    handler.names
}
