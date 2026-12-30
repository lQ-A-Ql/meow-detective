import { useTranslation } from 'react-i18next';
import { KeyValueField } from '@/components/data-display';
import { formatBytes } from '@/lib/format-bytes';
import type { NtfsAlternateStream } from '@/types/files';

const MAX_HEX_PREVIEW_BYTES = 32;

function isPrintableUtf8(bytes: Uint8Array): boolean {
  if (bytes.length === 0) return false;
  try {
    const decoded = new TextDecoder('utf-8', { fatal: true }).decode(bytes);
    for (let index = 0; index < decoded.length; index++) {
      const code = decoded.charCodeAt(index);
      const allowedControl = code === 0x09 || code === 0x0a || code === 0x0d;
      if (!allowedControl && (code < 0x20 || code === 0x7f)) {
        return false;
      }
    }
    return true;
  } catch {
    return false;
  }
}

function formatHexPreview(bytes: Uint8Array): string {
  const slice = bytes.subarray(0, MAX_HEX_PREVIEW_BYTES);
  const formatted = Array.from(slice, (byte) => byte.toString(16).padStart(2, '0')).join(' ');
  return bytes.length > MAX_HEX_PREVIEW_BYTES ? `${formatted} …` : formatted;
}

export function NtfsAlternateStreams({ streams }: { streams: NtfsAlternateStream[] }) {
  const { t } = useTranslation();
  if (streams.length === 0) return null;
  return (
    <div className="space-y-2 border-t border-forensics-divider pt-2">
      <div className="font-semibold text-forensics-text-primary">
        {t('fileBrowser.inspector.ntfs.alternateStreams', { count: streams.length })}
      </div>
      {streams.map((stream) => {
        const printable = isPrintableUtf8(stream.preview);
        const previewText =
          stream.preview.length === 0
            ? '-'
            : printable
              ? new TextDecoder('utf-8').decode(stream.preview)
              : formatHexPreview(stream.preview);
        return (
          <div key={stream.name} className="space-y-1 border-l border-forensics-divider pl-2">
            <KeyValueField label={t('fileBrowser.inspector.ntfs.streamName')} value={`:${stream.name}`} />
            <KeyValueField label={t('fileBrowser.inspector.ntfs.streamSize')} value={formatBytes(stream.size)} />
            <KeyValueField
              label={t('fileBrowser.inspector.ntfs.streamAllocatedSize')}
              value={formatBytes(stream.allocatedSize)}
            />
            <div className="whitespace-pre-wrap break-all text-[10px] text-forensics-text-secondary">{previewText}</div>
            {stream.previewTruncated ? (
              <div className="text-[10px] text-forensics-muted">
                {t('fileBrowser.inspector.ntfs.streamPreviewTruncated', {
                  shown: stream.preview.length,
                  total: stream.size.toString(),
                })}
              </div>
            ) : null}
          </div>
        );
      })}
    </div>
  );
}
