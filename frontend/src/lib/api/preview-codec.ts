import {
  MetadataStatus,
  IssueSeverity,
  type ImageMetadata as WireImageMetadata,
} from '@/gen/proto/meow/preview/image/v1/image_pb';
import { Band, MethodKind, Status, type ImageSteg as WireSteg } from '@/gen/proto/meow/preview/steg/v1/steg_pb';
import { OverlaySource, type RegistryKey } from '@/gen/proto/meow/preview/registry/v1/registry_pb';
import type { TechnicalFile } from '@/gen/proto/meow/preview/ntfs/v1/ntfs_pb';
import type {
  DocumentPreview,
  ImagePreview,
  MediaUrl,
  TextPreview,
} from '@/gen/proto/meow/preview/content/v1/content_pb';
import type { EvidenceBinding } from '@/gen/proto/meow/evidence/v1/binding_pb';
import type {
  DocumentPreviewResponse,
  ImageMetadata,
  ImageMetadataWarning,
  ImagePreviewResponse,
  ImageStegReport,
  NtfsTechnicalFile,
  RegistryBrowserKey,
} from '@/types/models';

export function requirePreviewBinding(value: { binding?: EvidenceBinding }): EvidenceBinding {
  if (!value.binding) throw new Error('Preview evidence binding is required');
  return value.binding;
}

export function textPreview(value: TextPreview): import('@/types/models').TextPreviewResponse {
  requirePreviewBinding(value);
  return { ...value, language: value.language ?? null };
}

export function imagePreview(value: ImagePreview): ImagePreviewResponse {
  requirePreviewBinding(value);
  return value;
}

export function documentPreview(value: DocumentPreview): DocumentPreviewResponse {
  requirePreviewBinding(value);
  return value;
}

export function mediaPreview(value: MediaUrl): import('@/types/models').MediaUrl {
  requirePreviewBinding(value);
  return {
    ...value,
    url: `evidence-media://handle/${mediaHandle(value.handleId)}`,
    canReadRanges: true,
  };
}

function mediaHandle(handleId: string): string {
  const bytes = new TextEncoder().encode(handleId);
  let binary = '';
  for (const byte of bytes) binary += String.fromCharCode(byte);
  return btoa(binary).replace(/\+/g, '-').replace(/\//g, '_').replace(/=/g, '');
}

export function hexSearchStatus(
  value: import('@/gen/proto/meow/preview/hex/v1/hex_pb').SearchStatus,
): import('@/types/models').HexSearchStatus {
  const labels = {
    1: 'queued',
    2: 'running',
    3: 'cancelling',
    4: 'completed',
    5: 'cancelled',
    6: 'failed',
  } as const;
  const phase = labels[value.phase as keyof typeof labels];
  if (!phase || !value.fileRef) throw new Error('Hex search status is invalid');
  return { ...value, phase };
}

export function imageMetadata(value: WireImageMetadata): ImageMetadata {
  requirePreviewBinding(value);
  const statuses = {
    [MetadataStatus.PRESENT]: 'present',
    [MetadataStatus.ABSENT]: 'absent',
    [MetadataStatus.UNSUPPORTED]: 'unsupported',
    [MetadataStatus.CORRUPT]: 'corrupt',
    [MetadataStatus.OVERSIZED]: 'oversized',
  } as const;
  const status = statuses[value.status as keyof typeof statuses];
  if (!status) throw new Error('Image metadata status is invalid');
  return {
    ...value,
    status,
    warnings: value.warnings.map(metadataWarning),
    exifBlocks: value.exifBlocks.map((block) => ({ ...block, warnings: block.warnings.map(metadataWarning) })),
    structure: value.structure
      ? {
          ...value.structure,
          findings: value.structure.findings.map((finding) => ({ ...finding, severity: severity(finding.severity) })),
          hashes: value.structure.hashes ?? {
            wholeFileSha256: undefined,
            trailingSha256: undefined,
            trailingHashedBytes: undefined,
          },
        }
      : undefined,
  };
}

function metadataWarning(value: WireImageMetadata['warnings'][number]): ImageMetadataWarning {
  return { ...value, severity: severity(value.severity) };
}

export function severity(value: IssueSeverity): 'info' | 'warning' | 'error' {
  const labels = {
    [IssueSeverity.INFO]: 'info',
    [IssueSeverity.WARNING]: 'warning',
    [IssueSeverity.ERROR]: 'error',
  } as const;
  const label = labels[value as keyof typeof labels];
  if (!label) throw new Error('Image issue severity is invalid');
  return label;
}

export function imageSteg(value: WireSteg): ImageStegReport {
  requirePreviewBinding(value);
  const statuses = {
    [Status.COMPLETED]: 'completed',
    [Status.UNSUPPORTED]: 'unsupported',
    [Status.OVERSIZED]: 'oversized',
    [Status.CORRUPT]: 'corrupt',
  } as const;
  const status = statuses[value.status as keyof typeof statuses];
  if (!status) throw new Error('Image steganalysis status is invalid');
  const convertAssessment = (input: NonNullable<WireSteg['global']>): NonNullable<ImageStegReport['global']> => ({
    ...input,
    band: band(input.band),
    methods: input.methods.map((method) => ({ ...method, method: methodKind(method.method) })),
  });
  return {
    ...value,
    status,
    global: value.global ? convertAssessment(value.global) : undefined,
    planes: value.planes.map((plane) => ({
      ...plane,
      assessment: plane.assessment ? convertAssessment(plane.assessment) : undefined,
    })),
    blocks: value.blocks.map((block) => ({ ...block, band: band(block.band) })),
    warnings: value.warnings.map((warning) => ({ ...warning, severity: severity(warning.severity) })),
  };
}

function band(value: Band): 'low' | 'medium' | 'high' | 'inconclusive' {
  const labels = {
    [Band.LOW]: 'low',
    [Band.MEDIUM]: 'medium',
    [Band.HIGH]: 'high',
    [Band.INCONCLUSIVE]: 'inconclusive',
  } as const;
  const label = labels[value as keyof typeof labels];
  if (!label) throw new Error('Image steganalysis band is invalid');
  return label;
}

function methodKind(value: MethodKind): 'chiSquare' | 'rs' | 'spa' {
  const labels = { [MethodKind.CHI_SQUARE]: 'chiSquare', [MethodKind.RS]: 'rs', [MethodKind.SPA]: 'spa' } as const;
  const label = labels[value as keyof typeof labels];
  if (!label) throw new Error('Image steganalysis method is invalid');
  return label;
}

export function ntfsPreview(value: TechnicalFile): NtfsTechnicalFile {
  requirePreviewBinding(value);
  return value;
}

export function registryPreview(value: RegistryKey): RegistryBrowserKey {
  requirePreviewBinding(value);
  const labels = {
    [OverlaySource.BASE]: 'base',
    [OverlaySource.RECOVERED]: 'recovered',
    [OverlaySource.MERGED]: 'merged',
  } as const;
  const overlaySource = labels[value.overlaySource as keyof typeof labels];
  if (!overlaySource) throw new Error('Registry overlay source is invalid');
  return { ...value, overlaySource };
}
