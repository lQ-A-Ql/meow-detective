import path from 'node:path';
import { createRequire } from 'node:module';

const require = createRequire(new URL('../../frontend/package.json', import.meta.url));
const ts = require('typescript');

function resolveProjectPath(relativePath, modulePath) {
  if (modulePath.startsWith('@/')) {
    return `frontend/src/${modulePath.slice(2)}`;
  }
  if (modulePath.startsWith('.')) {
    return path.posix.normalize(path.posix.join(path.posix.dirname(relativePath), modulePath));
  }
  return null;
}

export function extractFeatureEdges(relativePath, text) {
  const fromMatch = relativePath.match(/^frontend\/src\/features\/([^/]+)\//);
  if (!fromMatch) return [];
  const fromFeature = fromMatch[1];
  const source = ts.createSourceFile(
    relativePath,
    text,
    ts.ScriptTarget.Latest,
    true,
    relativePath.endsWith('.tsx') ? ts.ScriptKind.TSX : ts.ScriptKind.TS,
  );
  const targets = new Set();
  function visit(node) {
    if (
      (ts.isImportDeclaration(node) || ts.isExportDeclaration(node)) &&
      node.moduleSpecifier &&
      ts.isStringLiteral(node.moduleSpecifier)
    ) {
      const resolved = resolveProjectPath(relativePath, node.moduleSpecifier.text);
      const toMatch = resolved?.match(/^frontend\/src\/features\/([^/]+)(?:\/|$)/);
      if (toMatch && toMatch[1] !== fromFeature) {
        targets.add(toMatch[1]);
      }
    }
    ts.forEachChild(node, visit);
  }
  visit(source);
  return [...targets];
}

export function detectFeatureCycles(adjacency) {
  const color = new Map();
  const cycles = [];
  function dfs(node, stack) {
    color.set(node, 1);
    stack.push(node);
    for (const next of adjacency.get(node) ?? []) {
      const state = color.get(next) ?? 0;
      if (state === 1) {
        const start = stack.indexOf(next);
        cycles.push([...stack.slice(start), next]);
      } else if (state === 0) {
        dfs(next, stack);
      }
    }
    stack.pop();
    color.set(node, 2);
  }
  for (const node of [...adjacency.keys()].sort()) {
    if ((color.get(node) ?? 0) === 0) {
      dfs(node, []);
    }
  }
  return cycles;
}

export function inspectFrontendSource(relativePath, text) {
  const violations = [];
  if (relativePath.startsWith('frontend/src/gen/')) {
    return violations;
  }
  const source = ts.createSourceFile(
    relativePath,
    text,
    ts.ScriptTarget.Latest,
    true,
    relativePath.endsWith('.tsx') ? ts.ScriptKind.TSX : ts.ScriptKind.TS,
  );
  const isFeatureView = /^frontend\/src\/features\/[^/]+\/components\//.test(relativePath);
  const isStyle = /^frontend\/src\/(styles|design)\//.test(relativePath);
  const isDesign = /^frontend\/src\/design\//.test(relativePath);
  const isPrimitive = /^frontend\/src\/(app\/components\/ui|components)\//.test(relativePath);
  const isSharedComponent = /^frontend\/src\/(components|app\/components)\//.test(relativePath);
  const isSharedHook = /^frontend\/src\/hooks\//.test(relativePath);
  const isTypesLayer = /^frontend\/src\/types\//.test(relativePath);
  const isLibLayer = /^frontend\/src\/lib\//.test(relativePath);
  const currentFeature = relativePath.match(/^frontend\/src\/features\/([^/]+)\//)?.[1] ?? null;

  function report(node, message) {
    const { line } = source.getLineAndCharacterOfPosition(node.getStart(source));
    violations.push(`${relativePath}:${line + 1}: ${message}`);
  }
  if (relativePath.endsWith('.tsx') && text.trimEnd().split(/\r?\n/).length > 500) {
    violations.push(`${relativePath}: component files must stay within 500 lines`);
  }
  const importedRuntimeHooks = new Set();
  function checkModuleBoundary(node, modulePath) {
    const resolvedPath = resolveProjectPath(relativePath, modulePath);
    if (!resolvedPath) return null;

    // 1. Cross-feature and external imports must enter through features/<domain>/index.ts.
    const featureTarget = resolvedPath.match(/^frontend\/src\/features\/([^/]+)\/(.+)$/);
    if (featureTarget) {
      const [, targetFeature, innerPath] = featureTarget;
      const isBarrel = /^index(?:\.tsx?)?$/.test(innerPath);
      if (currentFeature !== targetFeature && !isBarrel) {
        report(node, `feature internals must be imported through @/features/${targetFeature} public barrel`);
      }
    }

    // 2. Prevent reverse layer dependencies.
    if (isSharedComponent) {
      if (
        resolvedPath.startsWith('frontend/src/features/') ||
        resolvedPath.startsWith('frontend/src/lib/api/') ||
        resolvedPath.startsWith('frontend/src/stores/')
      ) {
        report(node, 'shared components must not depend on features, stores, or api modules');
      }
    }
    if (isSharedHook && resolvedPath.startsWith('frontend/src/features/')) {
      report(node, 'shared hooks must not depend on feature modules');
    }
    if (isTypesLayer && resolvedPath.startsWith('frontend/src/features/')) {
      report(node, 'shared types must not depend on feature modules');
    }
    if (isLibLayer) {
      if (
        resolvedPath.startsWith('frontend/src/components/') ||
        resolvedPath.startsWith('frontend/src/app/') ||
        resolvedPath.startsWith('frontend/src/features/') ||
        resolvedPath.startsWith('frontend/src/stores/')
      ) {
        report(node, 'lib modules must not depend on UI components, app shell, features, or stores');
      }
    }
    if (isDesign) {
      if (resolvedPath.startsWith('frontend/src/gen/proto/') || resolvedPath.startsWith('frontend/src/features/')) {
        report(node, 'design tokens must not depend on generated protobuf wire types or features');
      }
    }
    if (isFeatureView && resolvedPath.startsWith('frontend/src/gen/proto/')) {
      report(node, 'feature views must not import generated protobuf wire types directly; use domain types');
    }

    return resolvedPath;
  }

  function checkContainerBoundary(node, modulePath, bindings) {
    if (!isFeatureView) return;
    if (/(?:^|\/)containers(?:\/|$)/.test(modulePath)) {
      report(node, 'feature views must not import or re-export containers; inject via container slots');
      return;
    }
    if (bindings && ts.isNamedImports(bindings)) {
      for (const item of bindings.elements) {
        if (item.isTypeOnly) continue;
        const importedName = item.propertyName?.text ?? item.name.text;
        if (/^.+?(?:Container|Controller)$/.test(importedName)) {
          report(item, 'feature views must not import containers or controllers; inject via container slots');
        }
      }
    }
    if (bindings && ts.isNamedExports(bindings)) {
      for (const item of bindings.elements) {
        if (item.isTypeOnly) continue;
        const exportedName = item.propertyName?.text ?? item.name.text;
        if (/^.+?(?:Container|Controller)$/.test(exportedName)) {
          report(item, 'feature views must not re-export containers or controllers');
        }
      }
    }
  }

  function visit(node) {
    if (ts.isExportDeclaration(node) && node.moduleSpecifier && ts.isStringLiteral(node.moduleSpecifier)) {
      checkModuleBoundary(node, node.moduleSpecifier.text);
      if (!node.isTypeOnly) {
        checkContainerBoundary(node, node.moduleSpecifier.text, node.exportClause);
      }
    }
    if (ts.isImportDeclaration(node) && ts.isStringLiteral(node.moduleSpecifier)) {
      const modulePath = node.moduleSpecifier.text;
      const clause = node.importClause;
      const resolvedPath = checkModuleBoundary(node, modulePath) ?? modulePath;
      if (clause && !clause.isTypeOnly) {
        checkContainerBoundary(node, modulePath, clause.namedBindings);
      }
      // UI-only translation/column factories and virtualizer libraries belong to rendering;
      // project state/IO hooks are resolved by path as well as imported symbol (including aliases).
      const projectHook =
        /^@\/hooks\//.test(modulePath) ||
        /(^|\/)(hooks|use-[^/]+)(\/|$)/.test(modulePath) ||
        (/^frontend\/src\/features\//.test(resolvedPath) &&
          !/^frontend\/src\/features\/[^/]+\/components\//.test(resolvedPath));
      if (clause && !clause.isTypeOnly && modulePath !== 'react' && modulePath !== 'react-i18next') {
        const bindings = clause.namedBindings;
        if (bindings && ts.isNamedImports(bindings)) {
          for (const item of bindings.elements) {
            if (item.isTypeOnly) continue;
            const importedName = item.propertyName?.text ?? item.name.text;
            if (projectHook && /^use[A-Z]/.test(importedName)) importedRuntimeHooks.add(item.name.text);
            if (isFeatureView && projectHook && (/^use[A-Z]/.test(importedName) || /^use[A-Z]/.test(item.name.text)))
              report(item, 'feature views may not execute runtime hooks; use a container');
          }
        }
        if (
          isFeatureView &&
          (/^@\/hooks\//.test(modulePath) ||
            /(^|\/)(hooks|use-[^/]+)(\/|$)/.test(modulePath) ||
            /^@\/lib\/(api|platform)\//.test(modulePath) ||
            /^@\/stores\//.test(modulePath))
        ) {
          report(node, 'feature views may import model contracts only as types');
        }
        if (
          isFeatureView &&
          bindings &&
          ts.isNamespaceImport(bindings) &&
          /features|(?:^|\/)hooks|(?:^|\/)use-/.test(modulePath)
        )
          report(node, 'namespace imports cannot bypass feature hook isolation');
      }
    }
    if (
      !isStyle &&
      (ts.isStringLiteral(node) ||
        ts.isNoSubstitutionTemplateLiteral(node) ||
        ts.isTemplateHead(node) ||
        ts.isTemplateMiddle(node) ||
        ts.isTemplateTail(node))
    ) {
      if (/#(?:[0-9a-f]{3,8})\b|(?:^|[^a-z0-9]|_)(?:rgb|hsl)a?\s*\(/i.test(node.text))
        report(node, 'literal colors, including Tailwind shadows, belong in theme tokens');
    }
    if (
      isFeatureView &&
      ts.isIdentifier(node) &&
      ['window', 'document', 'navigator', 'localStorage', 'sessionStorage'].includes(node.text)
    ) {
      const parent = node.parent;
      const isPropertyKey =
        (ts.isPropertyAccessExpression(parent) && parent.name === node) ||
        (ts.isPropertyAssignment(parent) && parent.name === node) ||
        ts.isTypeReferenceNode(parent) ||
        ts.isTypeQueryNode(parent) ||
        ts.isParameter(parent) ||
        ts.isVariableDeclaration(parent) ||
        ts.isBindingElement(parent) ||
        ts.isImportSpecifier(parent) ||
        ts.isExportSpecifier(parent);
      if (!isPropertyKey) {
        report(node, 'feature views must not access browser globals directly; move to a model/hook');
      }
    }
    if (isFeatureView && !isPrimitive && ts.isJsxAttribute(node) && node.name.getText(source) === 'className') {
      const content = node.initializer?.getText(source) ?? '';
      if (
        /\bshadow-(?:\[|workspace|context|sm|md|lg|xl)/.test(content) ||
        (/\brounded-(?:ctl|bl-shell)/.test(content) &&
          /\bborder(?:\s|$)/.test(content) &&
          /\bbg-forensics-(?:paper|surface|panel-strong)\b/.test(content))
      ) {
        report(node, 'card appearance must be owned by WorkspaceCard; inner sections stay flat');
      }
    }
    ts.forEachChild(node, visit);
  }
  visit(source);
  // Hook aliases are tracked from actual imported symbols, not filename suffixes.
  if (isFeatureView && importedRuntimeHooks.size) {
    function calls(node) {
      if (
        ts.isCallExpression(node) &&
        ts.isIdentifier(node.expression) &&
        importedRuntimeHooks.has(node.expression.text)
      )
        report(node, 'runtime orchestration belongs in a feature container/model');
      ts.forEachChild(node, calls);
    }
    calls(source);
  }
  return [...new Set(violations)];
}

export function inspectSvgAsset(relativePath, text) {
  return /@keyframes\b|\banimation\s*:|<(?:animate|animateMotion|animateTransform)\b/.test(text)
    ? [`${relativePath}: motion must live in styles/motion, separate from SVG geometry`]
    : [];
}
