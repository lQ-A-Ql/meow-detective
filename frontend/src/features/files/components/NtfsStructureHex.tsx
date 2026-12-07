import { useTranslation } from 'react-i18next';
import { HexViewer } from '@/components/viewers/HexViewer';
import { Button } from '@/app/components/ui/button';
import { Tooltip } from '@/app/components/ui/tooltip';
import { ActionIcon } from '@/components/controls/ActionIcon';
import { KeyValueField } from '@/components/data-display';
import type { SourceRange } from '@/gen/proto/meow/preview/ntfs/v1/ntfs_pb';

export interface NtfsStructureHexProps {
  hex?: { bytes: Uint8Array; offset: number; length: number; decoded: boolean };
  sourceRanges: SourceRange[];
  onDecodedChange?: (decoded: boolean) => void;
}

export function NtfsStructureHex({ hex, sourceRanges, onDecodedChange }: NtfsStructureHexProps) {
  const { t } = useTranslation();
  if (!hex) return null;
  const label = t(
    hex.decoded ? 'fileBrowser.inspector.ntfs.showSourceBytes' : 'fileBrowser.inspector.ntfs.showDecodedBytes',
  );
  return (
    <div className="space-y-2">
      <div>
        {t(
          hex.decoded
            ? 'fileBrowser.inspector.ntfs.decodedRecordBytes'
            : 'fileBrowser.inspector.ntfs.sourceRecordBytes',
        )}
      </div>
      <Tooltip content={label}>
        <Button
          aria-label={label}
          type="button"
          size="xs"
          variant="forensicsOutline"
          onClick={() => onDecodedChange?.(!hex.decoded)}
        >
          <ActionIcon name={hex.decoded ? 'eye-off' : 'eye'} />
        </Button>
      </Tooltip>
      {sourceRanges.map((range) => (
        <KeyValueField
          key={range.recordOffset}
          label={t('fileBrowser.inspector.ntfs.sourceRange', { offset: range.recordOffset, length: range.length })}
          value={range.sourceOffset.toString()}
        />
      ))}
      <div className="h-56 overflow-auto">
        <HexViewer
          rawBytes={hex.bytes}
          fileSize={BigInt(hex.bytes.length)}
          activeOffset={BigInt(hex.offset)}
          highlightRange={{ start: BigInt(hex.offset), end: BigInt(hex.offset + hex.length - 1) }}
        />
      </div>
    </div>
  );
}
