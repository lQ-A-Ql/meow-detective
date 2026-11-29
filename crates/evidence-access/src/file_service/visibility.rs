pub(crate) fn inferred_hidden_name(name: &str) -> bool {
    name.starts_with('.')
}

pub(crate) fn inferred_system_name(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "$recycle.bin"
            | "system volume information"
            | "pagefile.sys"
            | "hiberfil.sys"
            | "swapfile.sys"
    )
}

pub(crate) fn inferred_system_path(path: &str) -> bool {
    path.split(['/', '\\']).any(inferred_system_name)
}
