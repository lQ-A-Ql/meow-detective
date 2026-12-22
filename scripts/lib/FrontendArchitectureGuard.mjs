import fs from 'node:fs';
import path from 'node:path';
import process from 'node:process';
import {
  detectFeatureCycles,
  extractFeatureEdges,
  inspectFrontendSource,
  inspectSvgAsset,
} from './frontend-source-policy.mjs';

const nativePattern = /<(button|input|select|textarea|dialog|details|summary|label)\b/g;
const componentTextPattern = /[\u3400-\u9fff]/;
const sourcePattern = /\.(?:tsx|ts|svg)$/;

function filesUnder(root) {
  const result = [];
  for (const entry of fs.readdirSync(root, { withFileTypes: true })) {
    const file = path.join(root, entry.name);
    if (entry.isDirectory()) result.push(...filesUnder(file));
    else if (sourcePattern.test(entry.name)) result.push(file);
  }
  return result;
}

function relative(root, file) {
  return path.relative(root, file).replaceAll(path.sep, '/');
}

function lineAt(text, index) {
  return text.slice(0, index).split('\n').length;
}

function scan(root) {
  const violations = [];
  const sourceRoot = path.join(root, 'frontend', 'src');
  const featuresRoot = path.join(sourceRoot, 'features');
  if (fs.existsSync(featuresRoot)) {
    for (const entry of fs.readdirSync(featuresRoot, { withFileTypes: true })) {
      if (entry.isDirectory()) {
        const featureDir = path.join(featuresRoot, entry.name);
        const hasIndex =
          fs.existsSync(path.join(featureDir, 'index.ts')) ||
          fs.existsSync(path.join(featureDir, 'index.tsx'));
        if (!hasIndex) {
          violations.push(`frontend/src/features/${entry.name}: feature module must expose an index.ts public barrel`);
        }
        for (const child of fs.readdirSync(featureDir, { withFileTypes: true })) {
          if (child.isFile() && child.name.endsWith('.tsx')) {
            violations.push(
              `frontend/src/features/${entry.name}/${child.name}: loose TSX files are not allowed at feature root; move to components/ or containers/`,
            );
          }
        }
      } else if (/\.(?:tsx|ts)$/.test(entry.name)) {
        violations.push(
          `frontend/src/features/${entry.name}: loose files are not allowed at features root; move to lib/query or a feature module`,
        );
      }
    }
  }

  const featureAdjacency = new Map();
  for (const file of filesUnder(sourceRoot)) {
    const rel = relative(root, file);
    const text = fs.readFileSync(file, 'utf8');
    if (rel.endsWith('.svg')) {
      violations.push(...inspectSvgAsset(rel, text));
      continue;
    }
    violations.push(...inspectFrontendSource(rel, text));
    const fromFeature = rel.match(/^frontend\/src\/features\/([^/]+)\//)?.[1];
    if (fromFeature) {
      if (!featureAdjacency.has(fromFeature)) featureAdjacency.set(fromFeature, new Set());
      for (const target of extractFeatureEdges(rel, text)) {
        featureAdjacency.get(fromFeature).add(target);
      }
    }
    const isUiPrimitive = rel.startsWith('frontend/src/app/components/ui/');
    // Every feature component must consume the shared primitives. Native
    // controls are only allowed inside the primitive implementation itself;
    // this keeps keyboard, focus and visual behavior consistent across pages.
    if (!isUiPrimitive) {
      for (const match of text.matchAll(nativePattern)) {
        violations.push(`${rel}:${lineAt(text, match.index)} native <${match[1].toLowerCase()}> must use a shared UI primitive`);
      }
    }
    if (rel.startsWith('frontend/src/features/mcp/components/') && componentTextPattern.test(text)) {
      violations.push(`${rel}: hard-coded UI copy must use i18n resources`);
    }
    if (/\.(test|spec)\.(?:tsx|ts)$/.test(rel)) {
      violations.push(`${rel}: tests must live under frontend/tests`);
    }
  }
  for (const cycle of detectFeatureCycles(featureAdjacency)) {
    violations.push(`frontend/src/features: cyclic feature dependency detected: ${cycle.join(' -> ')}`);
  }
  return violations;
}

function selfTest() {
  if (!nativePattern.test('<select />')) throw new Error('native control pattern self-test failed');
  nativePattern.lastIndex = 0;
  if (!nativePattern.test('<details />')) throw new Error('native details pattern self-test failed');
  nativePattern.lastIndex = 0;
  if (!nativePattern.test('<label />')) throw new Error('native label pattern self-test failed');
  nativePattern.lastIndex = 0;
  if (!componentTextPattern.test('按钮')) throw new Error('copy pattern self-test failed');
  const view = 'frontend/src/features/case/components/View.tsx';
  const probes = [
    `import { useCaseWelcomeState as run } from '../use-case-welcome-state'; run();`,
    `<div className="shadow-[0_2px_8px_rgba(1,2,3,.1)]" />`,
    `<section className="rounded-ctl border bg-forensics-paper" />`,
    `import type { ReceiptRef } from '@/gen/proto/meow/evidence/v1/reference_pb';`,
    `import { Foo } from '@/features/jobs/components/Foo';`,
    `import { BarContainer } from '../containers/BarContainer';`,
    `import { BazContainer } from '@/features/jobs';`,
    `export const x = navigator.platform;`,
    '// line\n'.repeat(501),
  ];
  for (const probe of probes) if (!inspectFrontendSource(view, probe).length) throw new Error('architecture violation escaped the self-test');
  const layerProbes = [
    ['frontend/src/components/layout/Shell.tsx', `import { X } from '@/features/shell';`],
    ['frontend/src/hooks/use-demo.ts', `import { x } from '@/features/files';`],
    ['frontend/src/types/demo.ts', `export type { X } from '@/features/files';`],
    ['frontend/src/lib/demo.ts', `import { Icon } from '@/components/icons';`],
    ['frontend/src/design/demo.ts', `import { MountState } from '@/gen/proto/meow/mount/v1/mount_pb';`],
  ];
  for (const [file, code] of layerProbes) {
    if (!inspectFrontendSource(file, code).length) {
      throw new Error(`reverse layer violation escaped self-test for ${file}`);
    }
  }
  if (inspectFrontendSource(view, `import type { Model } from '../use-case-model'; const label = 'key';`).length)
    throw new Error('type-only contract rejected');
  if (inspectFrontendSource(view, `import { Panel } from '@/features/recovery'; export const x = Panel;`).length)
    throw new Error('valid cross-feature barrel component import rejected');
  if (!inspectSvgAsset('wordmark.svg', '<style>@keyframes write {}</style>').length)
    throw new Error('embedded SVG motion escaped guard');
  const cyclic = new Map([
    ['a', new Set(['b'])],
    ['b', new Set(['a'])],
  ]);
  if (detectFeatureCycles(cyclic).length === 0) throw new Error('feature cycle detection self-test failed');
  const acyclic = new Map([
    ['a', new Set(['b'])],
    ['b', new Set(['c'])],
  ]);
  if (detectFeatureCycles(acyclic).length !== 0) throw new Error('acyclic feature graph rejected');
  console.log('Frontend architecture guard self-test passed');
}

const args = process.argv.slice(2);
const root = args[args.indexOf('--root') + 1] ?? process.cwd();
if (args.includes('--self-test')) selfTest();
const violations = scan(root);
if (violations.length) {
  console.error(`Frontend architecture guard failed (${violations.length} violation(s))`);
  for (const violation of violations) console.error(violation);
  process.exitCode = 1;
} else if (!args.includes('--self-test')) {
  console.log('Frontend architecture guard passed');
}
