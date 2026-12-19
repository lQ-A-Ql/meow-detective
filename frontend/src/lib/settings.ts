import { BRAND_CODE_NAME } from '@/lib/branding';
import { clampHexChunkBytes, clampPreviewRangeLength } from '@/lib/preview-limits';

export type ResourceProfile = 'standard' | 'workstation';
export type ImportAnalysisMode = 'metadataOnly' | 'budgetedContent' | 'fullContent';

export interface LocalSettings {
  caseRoot: string;
  imageSearchPaths: string;
  devEventTrace: boolean;
  maxImportWorkers: string;
  maxAnalysisWorkers: string;
  resourceProfile: ResourceProfile;
  importAnalysisMode: ImportAnalysisMode;
  hexChunkBytes: string;
  maxViewerRangeLength: string;
  maxInlineImagePreviewBytes: string;
  maxInlineMediaPreviewBytes: string;
}

const STORAGE_KEY = `${BRAND_CODE_NAME}.localSettings`;

export const defaultSettings: LocalSettings = {
  caseRoot: `C:\\${BRAND_CODE_NAME}\\cases`,
  imageSearchPaths: 'E:\\cases\\; D:\\images\\',
  devEventTrace: false,
  maxImportWorkers: '',
  maxAnalysisWorkers: '',
  resourceProfile: 'standard',
  importAnalysisMode: 'metadataOnly',
  hexChunkBytes: '65536',
  maxViewerRangeLength: '1048576',
  maxInlineImagePreviewBytes: '5242880',
  maxInlineMediaPreviewBytes: '20971520',
};

export function readLocalSettings(): LocalSettings {
  let parsed: unknown;
  try {
    const raw = localStorage.getItem(STORAGE_KEY);
    if (!raw) return defaultSettings;
    parsed = JSON.parse(raw);
  } catch {
    return defaultSettings;
  }
  return normalizeSettings(parsed);
}

export function writeLocalSettings(settings: LocalSettings) {
  const normalized = normalizeSettings(settings);
  localStorage.setItem(STORAGE_KEY, JSON.stringify(normalized));
  return normalized;
}

export function validatePathList(value: string) {
  const paths = value
    .split(';')
    .map((item) => item.trim())
    .filter(Boolean);
  return paths.every((path) => !path.includes('\0'));
}

export function parsePathList(value: string) {
  return value
    .split(';')
    .map((item) => item.trim())
    .filter(Boolean);
}

export function formatPathList(paths: string[]) {
  return paths.join('; ');
}

function normalizeSettings(value: unknown): LocalSettings {
  if (!value || typeof value !== 'object') {
    return defaultSettings;
  }
  const candidate = value as Partial<LocalSettings>;
  return {
    caseRoot: typeof candidate.caseRoot === 'string' ? candidate.caseRoot : defaultSettings.caseRoot,
    imageSearchPaths:
      typeof candidate.imageSearchPaths === 'string' ? candidate.imageSearchPaths : defaultSettings.imageSearchPaths,
    devEventTrace: candidate.devEventTrace === true,
    maxImportWorkers:
      typeof candidate.maxImportWorkers === 'string' ? candidate.maxImportWorkers : defaultSettings.maxImportWorkers,
    maxAnalysisWorkers:
      typeof candidate.maxAnalysisWorkers === 'string'
        ? candidate.maxAnalysisWorkers
        : defaultSettings.maxAnalysisWorkers,
    resourceProfile:
      candidate.resourceProfile === undefined ? 'standard' : parseResourceProfile(candidate.resourceProfile),
    importAnalysisMode: isImportAnalysisMode(candidate.importAnalysisMode)
      ? candidate.importAnalysisMode
      : defaultSettings.importAnalysisMode,
    hexChunkBytes:
      typeof candidate.hexChunkBytes === 'string' ? candidate.hexChunkBytes : defaultSettings.hexChunkBytes,
    maxViewerRangeLength:
      typeof candidate.maxViewerRangeLength === 'string'
        ? candidate.maxViewerRangeLength
        : defaultSettings.maxViewerRangeLength,
    maxInlineImagePreviewBytes:
      typeof candidate.maxInlineImagePreviewBytes === 'string'
        ? candidate.maxInlineImagePreviewBytes
        : defaultSettings.maxInlineImagePreviewBytes,
    maxInlineMediaPreviewBytes:
      typeof candidate.maxInlineMediaPreviewBytes === 'string'
        ? candidate.maxInlineMediaPreviewBytes
        : defaultSettings.maxInlineMediaPreviewBytes,
  };
}

export function parseResourceProfile(value: unknown): ResourceProfile {
  if (value === 'standard' || value === 'workstation') return value;
  throw new RangeError('Resource profile is invalid');
}

function isImportAnalysisMode(value: unknown): value is ImportAnalysisMode {
  return value === 'metadataOnly' || value === 'budgetedContent' || value === 'fullContent';
}

export interface PreviewSettings {
  hexChunkBytes: number;
  maxViewerRangeLength: number;
  maxInlineImagePreviewBytes: bigint;
  maxInlineMediaPreviewBytes: bigint;
}

export function parsePositiveByteLimit(value: string): bigint | null {
  const input = value.trim();
  if (!/^[0-9]+$/.test(input)) return null;
  const parsed = BigInt(input);
  return parsed > 0n && parsed <= 18_446_744_073_709_551_615n ? parsed : null;
}

export function getPreviewSettings(): PreviewSettings {
  const local = readLocalSettings();
  const parse = (value: string, fallback: number) => {
    const trimmed = value.trim();
    if (!trimmed) return fallback;
    const parsed = Number(trimmed);
    return Number.isInteger(parsed) && parsed > 0 ? parsed : fallback;
  };
  const maxInlineImagePreviewBytes = parsePositiveByteLimit(local.maxInlineImagePreviewBytes);
  const maxInlineMediaPreviewBytes = parsePositiveByteLimit(local.maxInlineMediaPreviewBytes);
  if (maxInlineImagePreviewBytes === null || maxInlineMediaPreviewBytes === null) {
    throw new RangeError('Preview byte limits are invalid');
  }
  return {
    // Clamp to the transport contract: an oversized value would be silently truncated
    // by the backend while the viewer recorded the full requested length as loaded.
    hexChunkBytes: clampHexChunkBytes(parse(local.hexChunkBytes, 64 * 1024)),
    maxViewerRangeLength: clampPreviewRangeLength(parse(local.maxViewerRangeLength, 1024 * 1024)),
    maxInlineImagePreviewBytes,
    maxInlineMediaPreviewBytes,
  };
}
