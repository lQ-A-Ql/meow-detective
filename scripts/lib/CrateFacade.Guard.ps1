# Requires -Version 5.1
# The caller supplies the shared RustGuard lexical mask and validated source files.
if (-not ('Stage3.CrateFacadeGuard' -as [type])) {
  Add-Type -Language CSharp -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Text.RegularExpressions;

namespace Stage3
{
    public sealed class FacadeDiagnostic
    {
        public string Path;
        public int Line;
        public string Message;
        public override string ToString() { return Path + ":" + Line + ": " + Message; }
    }

    // This is a bounded source guard, not a Rust compiler or macro expander.
    // Module identities come from declarations and reexports, never letter case.
    public sealed class CrateFacadeGuard
    {
        private sealed class Token
        {
            public string Text;
            public int Index, Pair = -1;
            public Scope Scope;
        }
        private sealed class Source
        {
            public string Owner, FullPath, Path, Text, Mask;
            public bool Negative;
            public List<Token> Tokens = new List<Token>();
            public List<Scope> Scopes = new List<Scope>();
        }
        private sealed class Scope
        {
            public Source Source;
            public Scope Parent;
            public Module Module;
            public int Start, End;
            public Dictionary<string, List<Binding>> Names = NewNames();
            public List<Binding> Globs = new List<Binding>();
        }
        private sealed class Library
        {
            public string Owner, Name, CrateName, RootPath;
            public Module Root;
        }
        private sealed class Module
        {
            public string Name, Directory;
            public Library Library;
            public Module Parent;
            public Scope Scope;
        }
        private sealed class Binding
        {
            public string Name;
            public string[] Path;
            public bool Public, Glob;
            public Module Module;
            public bool Item;
            public Scope Scope;
            public int Index;
        }
        private sealed class Cursor
        {
            public Module Module;
            public Library Policy;
            public int Depth;
            public bool Forbidden;
            public Cursor Copy() { return (Cursor)MemberwiseClone(); }
        }
        private sealed class UsePath
        {
            public string[] Segments;
            public string Alias;
            public bool Glob;
            public int Index;
        }

        private readonly Dictionary<string, Library> libraries = new Dictionary<string, Library>(StringComparer.Ordinal);
        private readonly Dictionary<string, Source> sources;
        private readonly Dictionary<string, Dictionary<string, Library>> dependencies = new Dictionary<string, Dictionary<string, Library>>(StringComparer.Ordinal);
        private readonly Dictionary<string, Library> crateNames = new Dictionary<string, Library>(StringComparer.Ordinal);
        private readonly List<FacadeDiagnostic> diagnostics = new List<FacadeDiagnostic>();
        private readonly HashSet<string> diagnosticKeys = new HashSet<string>(StringComparer.Ordinal);
        private readonly List<Source> contextualSources = new List<Source>();
        private readonly Dictionary<string, int> caps = new Dictionary<string, int>(StringComparer.Ordinal) {
            { "persistence-sqlite", 3 }, { "persistence-source", 9 }, { "source-kernel", 6 },
            { "app-services", 9 }, { "evidence-access", 8 }, { "import-core", 4 }, { "structure-runtime", 4 }
        };

        public CrateFacadeGuard()
        {
            sources = new Dictionary<string, Source>(Environment.OSVersion.Platform == PlatformID.Win32NT ? StringComparer.OrdinalIgnoreCase : StringComparer.Ordinal);
        }
        private static Dictionary<string, List<Binding>> NewNames()
        { return new Dictionary<string, List<Binding>>(StringComparer.Ordinal); }
        public void AddLibrary(string owner, string name, string crateName, string rootPath)
        {
            if (libraries.ContainsKey(owner)) throw new InvalidOperationException("More than one library target for " + name);
            var library = new Library { Owner = owner, Name = name, CrateName = crateName.Replace('-', '_'), RootPath = Path.GetFullPath(rootPath) };
            libraries.Add(owner, library);
            if (crateNames.ContainsKey(library.CrateName)) throw new InvalidOperationException("Ambiguous workspace library target " + library.CrateName);
            crateNames.Add(library.CrateName, library);
        }
        public void AddDependency(string owner, string alias, string target)
        {
            if (!libraries.ContainsKey(target)) return;
            Dictionary<string, Library> names;
            if (!dependencies.TryGetValue(owner, out names)) dependencies.Add(owner, names = new Dictionary<string, Library>(StringComparer.Ordinal));
            alias = alias.Replace('-', '_');
            Library existing;
            if (names.TryGetValue(alias, out existing) && existing.Owner != target)
                throw new InvalidOperationException("Ambiguous workspace dependency alias " + alias);
            names[alias] = libraries[target];
        }
        public void AddSource(string owner, string fullPath, string path, string text, string mask, bool negative)
        {
            var source = new Source { Owner = owner, FullPath = Path.GetFullPath(fullPath), Path = path, Text = text, Mask = mask, Negative = negative };
            Tokenize(source);
            sources.Add(source.FullPath, source);
        }
        private static void Tokenize(Source source)
        {
            var root = new Scope { Source = source, Start = 0 };
            source.Scopes.Add(root);
            var scope = root;
            var delimiters = new Stack<int>();
            foreach (Match match in Regex.Matches(source.Mask, @"r#[A-Za-z_][A-Za-z0-9_]*|[A-Za-z_][A-Za-z0-9_]*|::|[^\s]"))
            {
                string text = match.Value.StartsWith("r#", StringComparison.Ordinal) ? match.Value.Substring(2) : match.Value;
                var token = new Token { Text = text, Index = match.Index, Scope = scope };
                int position = source.Tokens.Count;
                source.Tokens.Add(token);
                if (text == "{")
                {
                    var child = new Scope { Source = source, Parent = scope, Start = position + 1 };
                    source.Scopes.Add(child);
                    scope = child;
                }
                if (text == "{" || text == "(" || text == "[") delimiters.Push(position);
                if (text == "}" || text == ")" || text == "]")
                {
                    if (delimiters.Count == 0) continue;
                    int opening = delimiters.Pop();
                    source.Tokens[opening].Pair = position;
                    token.Pair = opening;
                    if (text == "}") { scope.End = position; scope = scope.Parent ?? root; }
                }
            }
            root.End = source.Tokens.Count;
        }
        private static bool Identifier(string value) { return Regex.IsMatch(value, @"^[A-Za-z_][A-Za-z0-9_]*$"); }
        private static bool PathIdentifier(Source source, Token token)
        {
            if (!Identifier(token.Text)) return false;
            if (token.Index + 1 < source.Mask.Length && source.Mask[token.Index] == 'r' && source.Mask[token.Index + 1] == '#') return true;
            return !Regex.IsMatch(token.Text, @"^(?:return|break|yield|let|else|use|pub|mod|type|impl|for|in|as|fn|struct|enum|trait|const|static|extern|unsafe|async|move|where|if|while|loop|match|dyn|ref|mut)$");
        }
        private static void AddBinding(Scope scope, Binding binding)
        {
            binding.Scope = scope;
            if (binding.Glob) { scope.Globs.Add(binding); return; }
            List<Binding> values;
            if (!scope.Names.TryGetValue(binding.Name, out values)) scope.Names.Add(binding.Name, values = new List<Binding>());
            values.Add(binding);
        }
        private static bool IsPublic(List<Token> tokens, int index)
        { return index > 0 && tokens[index - 1].Text == "pub"; }
        private static List<UsePath> ParseUse(List<Token> tokens, int start, int end)
        {
            var result = new List<UsePath>();
            int position = start;
            ParseUseTree(tokens, ref position, end, new List<string>(), result);
            return result;
        }
        private static void ParseUseTree(List<Token> tokens, ref int position, int end, List<string> prefix, List<UsePath> result)
        {
            var path = new List<string>(prefix);
            int index = position < end ? tokens[position].Index : 0;
            if (position < end && tokens[position].Text == "::") { path.Add("::"); position++; }
            while (position < end)
            {
                string value = tokens[position].Text;
                if (value == "{")
                {
                    position++;
                    while (position < end && tokens[position].Text != "}")
                    {
                        ParseUseTree(tokens, ref position, end, path, result);
                        if (position < end && tokens[position].Text == ",") position++; else break;
                    }
                    if (position < end && tokens[position].Text == "}") position++;
                    return;
                }
                if (value == "*")
                {
                    result.Add(new UsePath { Segments = path.ToArray(), Glob = true, Index = index }); position++; return;
                }
                if (!Identifier(value)) return;
                path.Add(value); position++;
                if (position < end && tokens[position].Text == "::") { position++; continue; }
                string alias = null;
                if (position + 1 < end && tokens[position].Text == "as") { alias = tokens[position + 1].Text; position += 2; }
                if (path.Count > 1 && path[path.Count - 1] == "self") path.RemoveAt(path.Count - 1);
                result.Add(new UsePath { Segments = path.ToArray(), Alias = alias, Index = index });
                return;
            }
        }
        private static void ParseImports(Source source)
        {
            var tokens = source.Tokens;
            for (int index = 0; index < tokens.Count; index++)
            {
                if (tokens[index].Text == "use")
                {
                    int end = index + 1;
                    while (end < tokens.Count && tokens[end].Text != ";") end++;
                    if (end == tokens.Count) continue;
                    foreach (var use in ParseUse(tokens, index + 1, end))
                    {
                        if (use.Segments.Length == 0) continue;
                        AddBinding(tokens[index].Scope, new Binding { Name = use.Alias ?? use.Segments.Last(), Path = use.Segments,
                            Public = IsPublic(tokens, index), Glob = use.Glob, Index = use.Index });
                    }
                    index = end;
                }
                else if (tokens[index].Text == "extern" && index + 2 < tokens.Count && tokens[index + 1].Text == "crate")
                {
                    string name = tokens[index + 2].Text;
                    string alias = index + 4 < tokens.Count && tokens[index + 3].Text == "as" ? tokens[index + 4].Text : name;
                    AddBinding(tokens[index].Scope, new Binding { Name = alias, Path = new [] { "::", name }, Public = IsPublic(tokens, index), Index = tokens[index].Index });
                }
            }
        }
        private Module BuildModule(Library library, Module parent, string name, Scope scope, string directory, HashSet<string> activeFiles)
        {
            if (scope.Module != null && scope.Module.Parent == parent && scope.Module.Library == library) return scope.Module;
            if (scope.Module != null || scope.Source.Owner != library.Owner || (scope.Source.Negative && parent != null))
            {
                // A physical #[path] helper can have different parents in separate targets.
                // Give each parent independent tokens, bindings and enclosing-module state.
                Source original = scope.Source;
                var context = new Source { Owner = library.Owner, FullPath = original.FullPath, Path = original.Path,
                    Text = original.Text, Mask = original.Mask, Negative = false };
                Tokenize(context);
                ParseImports(context);
                contextualSources.Add(context);
                scope = context.Scopes.First(s => s.Start == scope.Start && s.End == scope.End);
            }
            var module = new Module { Library = library, Parent = parent, Name = name, Scope = scope, Directory = directory };
            scope.Module = module;
            BuildDeclarations(library, module, scope, directory, activeFiles);
            return module;
        }
        private void BuildDeclarations(Library library, Module module, Scope scope, string directory, HashSet<string> activeFiles)
        {
            var tokens = scope.Source.Tokens;
            for (int index = scope.Start; index < scope.End; index++)
            {
                var token = tokens[index];
                if (token.Scope != scope) continue;
                if ((token.Text == "mod" || token.Text == "struct" || token.Text == "enum" || token.Text == "trait" || token.Text == "type" ||
                    token.Text == "union" || token.Text == "fn" || token.Text == "const" || token.Text == "static") && index + 1 < scope.End && Identifier(tokens[index + 1].Text))
                {
                    string childName = tokens[index + 1].Text;
                    var binding = new Binding { Name = childName, Public = IsPublic(tokens, index), Item = token.Text != "mod", Index = token.Index };
                    if (token.Text == "mod" && index + 2 < scope.End)
                    {
                        if (tokens[index + 2].Text == "{")
                        {
                            int begin = index + 3;
                            Scope child = scope.Source.Scopes.First(s => s.Start == begin);
                            binding.Module = BuildModule(library, module, childName, child, Path.Combine(directory, childName), activeFiles);
                        }
                        else if (tokens[index + 2].Text == ";")
                        {
                            Source childSource = null;
                            string target = Path.Combine(directory, childName + ".rs");
                            if (!sources.TryGetValue(Path.GetFullPath(target), out childSource))
                                sources.TryGetValue(Path.GetFullPath(Path.Combine(directory, childName, "mod.rs")), out childSource);
                            // #[path] is already policy-checked for production by RustGuard.Common.
                            string before = scope.Source.Text.Substring(0, token.Index);
                            Match attribute = Regex.Match(before, @"#\s*\[\s*path\s*=\s*""([^""\r\n]+)""\s*\]\s*(?:pub(?:\s*\([^)]*\))?\s+)?$");
                            if (attribute.Success && scope.Source.Mask[attribute.Index] == '#')
                                sources.TryGetValue(Path.GetFullPath(Path.Combine(Path.GetDirectoryName(scope.Source.FullPath), attribute.Groups[1].Value)), out childSource);
                            if (childSource != null && activeFiles.Add(childSource.FullPath))
                            {
                                string childDirectory = Path.GetFileName(childSource.FullPath) == "mod.rs" ? Path.GetDirectoryName(childSource.FullPath) : Path.Combine(Path.GetDirectoryName(childSource.FullPath), Path.GetFileNameWithoutExtension(childSource.FullPath));
                                binding.Module = BuildModule(library, module, childName, childSource.Scopes[0], childDirectory, activeFiles);
                                activeFiles.Remove(childSource.FullPath);
                            }
                            else binding.Module = new Module { Library = library, Parent = module, Name = childName, Directory = Path.Combine(directory, childName) };
                        }
                    }
                    AddBinding(scope, binding);
                }
            }
            // Function/statement blocks inherit lexical bindings but are not modules.
            // Register their local declarations too, including local helper modules.
            foreach (Scope child in scope.Source.Scopes.Where(s => s.Parent == scope && s.Module == null).ToArray())
                BuildDeclarations(library, module, child, directory, activeFiles);
        }
        private static Module EnclosingModule(Scope scope)
        {
            for (; scope != null; scope = scope.Parent) if (scope.Module != null) return scope.Module;
            return null;
        }
        private Library External(string owner, string name)
        {
            Dictionary<string, Library> names;
            Library library;
            if (dependencies.TryGetValue(owner, out names) && names.TryGetValue(name, out library)) return library;
            return libraries.TryGetValue(owner, out library) && library.CrateName == name ? library : null;
        }
        private List<Cursor> ResolveBinding(Binding binding, HashSet<Binding> active)
        {
            if (binding.Module != null) return new List<Cursor> { new Cursor { Module = binding.Module, Policy = binding.Module.Library } };
            if (binding.Item) return new List<Cursor> { new Cursor() };
            if (!active.Add(binding)) return new List<Cursor>();
            var result = Resolve(binding.Scope, binding.Path, active, binding.Public);
            active.Remove(binding);
            return result;
        }
        private static Cursor Advance(Cursor current, Cursor member, string owner)
        {
            Cursor selected = member.Copy();
            // A local helper can reexport an external facade. Retain that
            // external path's depth instead of making it an owned-crate path.
            if (member.Module != null && current.Policy != null && current.Policy.Owner == owner && member.Policy != null && member.Policy.Owner != owner)
            {
                selected.Forbidden = member.Forbidden;
                return selected;
            }
            selected.Policy = current.Policy;
            selected.Depth = current.Depth + (selected.Module == null ? 0 : 1);
            selected.Forbidden = current.Forbidden || selected.Depth > 1;
            return selected;
        }
        private List<Cursor> Lookup(Scope scope, string name, bool lexical, HashSet<Binding> active, bool preferPublic = false)
        {
            for (Scope current = scope; current != null; current = lexical ? current.Parent : null)
            {
                List<Binding> bindings;
                var result = new List<Cursor>();
                if (current.Names.TryGetValue(name, out bindings))
                {
                    var selected = preferPublic && bindings.Any(b => b.Public) ? bindings.Where(b => b.Public) : bindings;
                    foreach (Binding binding in selected) result.AddRange(ResolveBinding(binding, active));
                    // A named import shadows glob candidates even when its external
                    // non-workspace owner (for example std::io) is opaque to this guard.
                    return result.Count > 0 ? result : new List<Cursor> { new Cursor() };
                }
                foreach (var glob in current.Globs)
                {
                    if (!active.Add(glob)) continue;
                    foreach (Cursor target in Resolve(glob.Scope, glob.Path, active))
                        if (target.Module != null && target.Module.Scope != null)
                            foreach (Cursor member in Lookup(target.Module.Scope, name, false, active))
                            {
                                result.Add(Advance(target, member, scope.Source.Owner));
                            }
                    active.Remove(glob);
                }
                if (result.Count > 0) return result;
                // Rust modules do not inherit their parent's lexical names.
                // Explicit super/crate paths and imported globs resolve above.
                if (current.Module != null) break;
            }
            return new List<Cursor>();
        }
        private List<Cursor> Resolve(Scope scope, string[] path, HashSet<Binding> active, bool publicTerminal = false)
        {
            if (path == null || path.Length == 0) return new List<Cursor>();
            int position = path[0] == "::" ? 1 : 0;
            if (position == path.Length) return new List<Cursor>();
            string first = path[position++];
            Module local = EnclosingModule(scope);
            var values = new List<Cursor>();
            if ((first == "crate" || first == "self" || first == "super") && local != null)
            {
                Module selected = first == "crate" ? local.Library.Root : first == "super" ? local.Parent : local;
                if (selected != null) values.Add(new Cursor { Module = selected, Policy = selected.Library });
            }
            else
            {
                if (path[0] != "::") values = Lookup(scope, first, true, active);
                if (values.Count == 0)
                {
                    Library library = External(scope.Source.Owner, first);
                    if (library != null) values.Add(new Cursor { Module = library.Root, Policy = library });
                }
            }
            for (; position < path.Length; position++)
            {
                var next = new List<Cursor>();
                foreach (Cursor current in values)
                {
                    if (current.Module == null) { next.Add(current); continue; } // Enum variants and associated items are not modules.
                    if (path[position] == "self") { next.Add(current); continue; }
                    if (path[position] == "super")
                    {
                        if (current.Module.Parent != null) { Cursor up = current.Copy(); up.Module = current.Module.Parent; up.Depth = Math.Max(0, up.Depth - 1); next.Add(up); }
                        continue;
                    }
                    List<Cursor> members = current.Module.Scope == null ? new List<Cursor>() : Lookup(current.Module.Scope, path[position], false, active,
                        position == path.Length - 1 && (publicTerminal || (current.Policy != null && current.Policy.Owner != scope.Source.Owner)));
                    if (members.Count == 0) { Cursor unknown = current.Copy(); unknown.Module = null; next.Add(unknown); }
                    foreach (Cursor member in members)
                    {
                        next.Add(Advance(current, member, scope.Source.Owner));
                    }
                }
                values = next;
            }
            return values;
        }
        private void Report(Source source, int index, string message)
        {
            int line = 1;
            for (int offset = 0; offset < index && offset < source.Mask.Length; offset++) if (source.Mask[offset] == '\n') line++;
            string key = source.Path + ":" + line + ":" + message;
            if (diagnosticKeys.Add(key)) diagnostics.Add(new FacadeDiagnostic { Path = source.Path, Line = line, Message = message });
        }
        private void CheckPath(Scope scope, string[] path, int index)
        {
            if (scope.Source.Negative) return;
            foreach (Cursor cursor in Resolve(scope, path, new HashSet<Binding>()))
                if (cursor.Forbidden && cursor.Policy != null && cursor.Policy.Owner != scope.Source.Owner && cursor.Policy.Name != "domain" && cursor.Policy.Name != "transport")
                    Report(scope.Source, index, "cross-crate path '" + String.Join("::", path) + "' reaches a nested workspace module (target=" + cursor.Policy.Name + "); import an item through a root facade");
        }
        private void CheckSource(Source source)
        {
            foreach (Scope scope in source.Scopes)
            {
                foreach (var bindings in scope.Names.Values)
                    foreach (var binding in bindings) if (binding.Path != null) CheckPath(scope, binding.Path, binding.Index);
                foreach (var glob in scope.Globs) CheckPath(scope, glob.Path, glob.Index);
            }
            var tokens = source.Tokens;
            for (int index = 0; index + 2 < tokens.Count; index++)
            {
                // ParseImports already checked each expanded absolute use-tree leaf.
                // Re-reading a nested group leaf here drops its parent prefix.
                if (tokens[index].Text == "use")
                {
                    while (index < tokens.Count && tokens[index].Text != ";") index++;
                    continue;
                }
                if (!PathIdentifier(source, tokens[index]) || tokens[index + 1].Text != "::") continue;
                bool absolute = index > 0 && tokens[index - 1].Text == "::";
                if (absolute && index > 1 && PathIdentifier(source, tokens[index - 2])) continue;
                var path = absolute ? new List<string> { "::", tokens[index].Text } : new List<string> { tokens[index].Text };
                int end = index;
                while (end + 2 < tokens.Count && tokens[end + 1].Text == "::" && Identifier(tokens[end + 2].Text))
                { end += 2; path.Add(tokens[end].Text); }
                CheckPath(tokens[index].Scope, path.ToArray(), tokens[index].Index);
                index = end;
            }
        }
        private Dictionary<string, List<Binding>> PublicBindings(Module module, HashSet<Module> active)
        {
            var result = NewNames();
            if (module.Scope == null || !active.Add(module)) return result;
            foreach (var pair in module.Scope.Names)
            {
                var bindings = pair.Value.Where(b => b.Public).ToList();
                if (bindings.Count > 0) result.Add(pair.Key, bindings);
            }
            foreach (var glob in module.Scope.Globs.Where(b => b.Public))
                foreach (var target in ResolveBinding(glob, new HashSet<Binding>()))
                    if (target.Module != null)
                        foreach (var pair in PublicBindings(target.Module, active))
                        {
                            List<Binding> bindings;
                            if (!result.TryGetValue(pair.Key, out bindings)) result.Add(pair.Key, bindings = new List<Binding>());
                            bindings.AddRange(pair.Value);
                        }
            active.Remove(module);
            return result;
        }
        private void CheckSurface(Library library)
        {
            int cap;
            if (!caps.TryGetValue(library.Name, out cap) || library.Root == null) return;
            var publicModules = new Dictionary<string, List<Cursor>>(StringComparer.Ordinal);
            foreach (var pair in PublicBindings(library.Root, new HashSet<Module>()))
            {
                var targets = pair.Value.SelectMany(b => ResolveBinding(b, new HashSet<Binding>())).Where(c => c.Module != null).ToList();
                if (targets.Count > 0) publicModules.Add(pair.Key, targets);
            }
            int count = library.Root.Scope.Names.Values.SelectMany(b => b).Count(b => b.Public && b.Module != null && b.Path == null);
            if (count > cap) Report(library.Root.Scope.Source, 0, library.Name + " declares " + count + " top-level pub mod entries; cap=" + cap);
            foreach (var pair in publicModules)
                foreach (Cursor target in pair.Value)
                    foreach (var nested in PublicBindings(target.Module, new HashSet<Module>()))
                        foreach (Binding binding in nested.Value)
                            if (ResolveBinding(binding, new HashSet<Binding>()).Any(c => c.Module != null))
                                Report(binding.Scope.Source, binding.Index, library.Name + " exposes nested public module '" + pair.Key + "::" + nested.Key + "'; flatten item exports into the facade");
        }
        public FacadeDiagnostic[] Analyze()
        {
            foreach (Source source in sources.Values) ParseImports(source);
            foreach (Library library in libraries.Values)
            {
                Source source;
                if (!sources.TryGetValue(library.RootPath, out source)) throw new InvalidOperationException("Library root was not scanned: " + library.RootPath);
                library.Root = BuildModule(library, null, library.CrateName, source.Scopes[0], Path.GetDirectoryName(source.FullPath), new HashSet<string>(sources.Comparer) { source.FullPath });
            }
            // Build standalone test/bench/example and otherwise unlinked source
            // trees too: local helper modules may reexport external aliases.
            foreach (Source source in sources.Values.OrderBy(s => s.Path.Count(c => c == '/')).ThenBy(s => s.Path, StringComparer.Ordinal))
            {
                if (source.Scopes[0].Module != null) continue;
                Library owner;
                libraries.TryGetValue(source.Owner, out owner);
                bool production = owner != null && source.FullPath.StartsWith(Path.GetDirectoryName(owner.RootPath) + Path.DirectorySeparatorChar,
                    Environment.OSVersion.Platform == PlatformID.Win32NT ? StringComparison.OrdinalIgnoreCase : StringComparison.Ordinal);
                Library local = production ? owner : new Library { Owner = source.Owner, Name = owner == null ? source.Owner : owner.Name, CrateName = "crate", RootPath = source.FullPath };
                string directory = production ? Path.Combine(Path.GetDirectoryName(source.FullPath), Path.GetFileNameWithoutExtension(source.FullPath)) : Path.GetDirectoryName(source.FullPath);
                Module module = BuildModule(local, production ? owner.Root : null, Path.GetFileNameWithoutExtension(source.FullPath), source.Scopes[0], directory,
                    new HashSet<string>(sources.Comparer) { source.FullPath });
                if (!production) local.Root = module;
            }
            foreach (Library library in libraries.Values) CheckSurface(library);
            foreach (Source source in sources.Values.Concat(contextualSources)) CheckSource(source);
            return diagnostics.OrderBy(d => d.Path, StringComparer.Ordinal).ThenBy(d => d.Line).ThenBy(d => d.Message, StringComparer.Ordinal).ToArray();
        }
    }
}
'@
}
