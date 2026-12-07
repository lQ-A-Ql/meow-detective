import type { ComponentProps } from 'react';
import { render, screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { FilePreviewTabs } from '@/components/preview/FilePreviewTabs';
import type { FileHexViewerState, ImageMetadata } from '@/types/viewer';
import { create } from '@bufbuild/protobuf';
import { FileHandleSchema, FilePreviewKind } from '@/gen/proto/meow/viewer/v1/viewer_pb';
import { DocumentPreviewSchema } from '@/gen/proto/meow/preview/content/v1/content_pb';
import { fileReferenceMessage } from '../../support/file-reference-message';

const metadata: ImageMetadata = {
  status: 'present',
  format: 'tiff',
  width: 640,
  height: 480,
  make: 'Canon',
  warnings: [],
  exifBlocks: [],
};

function renderPreview(overrides: Partial<ComponentProps<typeof FilePreviewTabs>>) {
  return render(
    <FilePreviewTabs
      viewerTab="preview"
      setViewerTab={vi.fn()}
      viewer={undefined}
      previewKind={undefined}
      onHexJumpInputChange={vi.fn()}
      onHexJump={async () => false}
      onLoadNextHexRange={vi.fn()}
      onLoadPreviousHexRange={vi.fn()}
      textPreview={null}
      imagePreview={null}
      mediaUrl={null}
      documentPreview={null}
      selectedFile={undefined}
      {...overrides}
    />,
  );
}

function emptyHexState(overrides: Partial<FileHexViewerState>): FileHexViewerState {
  return {
    handle: create(FileHandleSchema, { handleId: 'file:empty', size: 0n }),
    mode: 'full',
    chunkSize: 64 * 1024,
    fileSize: 0n,
    rawBytes: new Uint8Array(),
    baseOffset: 0n,
    loadedRanges: [{ start: 0n, end: 0n }],
    activeOffset: 0n,
    jumpOffsetInput: '0x0',
    isFullyLoaded: true,
    isLoadingMore: false,
    hasMoreBefore: false,
    hasMoreAfter: false,
    ...overrides,
  };
}

describe('FilePreviewTabs', () => {
  it('sizes spreadsheet and database tables from their actual preview rows', () => {
    const { container } = render(
      <div className="h-[600px]">
        <FilePreviewTabs
          viewerTab="preview"
          setViewerTab={vi.fn()}
          viewer={undefined}
          previewKind="document"
          onHexJumpInputChange={vi.fn()}
          onHexJump={async () => false}
          onLoadNextHexRange={vi.fn()}
          onLoadPreviousHexRange={vi.fn()}
          textPreview={null}
          imagePreview={null}
          mediaUrl={null}
          documentPreview={create(DocumentPreviewSchema, {
            kind: 'spreadsheet',
            summary: 'Sheet1',
            sections: [
              {
                title: 'Sheet1',
                lines: [],
                table: {
                  columns: ['Name', 'Value'],
                  rows: [{ cells: ['alpha', '1'] }, { cells: ['beta', '2'] }],
                },
              },
            ],
            truncated: false,
          })}
          selectedFile={undefined}
        />
      </div>,
    );

    expect(screen.getByText('alpha')).toBeDefined();
    const tableFrame = container.querySelector<HTMLElement>('[style*="height: min"]');
    expect(tableFrame).toHaveStyle({
      height: 'min(108px, min(60vh, 35rem))',
    });
  });

  it('says a zero-byte file is empty instead of asking for a selection', () => {
    render(
      <FilePreviewTabs
        viewerTab="hex"
        setViewerTab={vi.fn()}
        viewer={emptyHexState({})}
        previewKind={undefined}
        onHexJumpInputChange={vi.fn()}
        onHexJump={async () => false}
        onLoadNextHexRange={vi.fn()}
        onLoadPreviousHexRange={vi.fn()}
        textPreview={null}
        imagePreview={null}
        mediaUrl={null}
        documentPreview={null}
        selectedFile={{
          id: 'file:empty',
          path: '/evidence/empty.txt',
          name: 'empty.txt',
          entryType: 'file',
          size: 0n,
          deleted: false,
          hidden: false,
          system: false,
          readOnly: false,
          archive: false,
          encrypted: false,
          evidenceRef: fileReferenceMessage('empty'),
        }}
      />,
    );

    expect(screen.getByText(/空文件（0 字节）/)).toBeDefined();
    expect(screen.queryByText('选择文件后显示十六进制预览')).toBeNull();
  });

  it('shows the metadata-only hint for TIFF without rendering an image viewer', () => {
    const { container } = renderPreview({
      previewKind: 'imageMetadataOnly',
      selectedFile: {
        id: 'file:tiff',
        path: '/evidence/page.tif',
        name: 'page.tif',
        entryType: 'file',
        size: 1024n,
        deleted: false,
        hidden: false,
        system: false,
        readOnly: false,
        archive: false,
        encrypted: false,
        evidenceRef: fileReferenceMessage('tiff'),
      },
    });

    expect(screen.getByText('仅元数据图片')).toBeDefined();
    expect(screen.getByText('TIFF 仅支持元数据解析，浏览器不支持内联预览。')).toBeDefined();
    expect(container.querySelector('img')).toBeNull();
  });

  it('renders the metadata panel for image and metadata-only kinds', () => {
    const { rerender } = renderPreview({
      viewerTab: 'metadata',
      previewKind: 'image',
      imageMetadata: metadata,
      fileHandle: create(FileHandleSchema, {
        handleId: 'handle:1',
        size: 1024n,
        mime: 'image/jpeg',
        previewKind: FilePreviewKind.IMAGE,
      }),
    });
    expect(screen.getByText('EXIF 属性')).toBeDefined();
    expect(screen.getByText('tiff')).toBeDefined();

    rerender(
      <FilePreviewTabs
        viewerTab="metadata"
        setViewerTab={vi.fn()}
        viewer={undefined}
        previewKind="imageMetadataOnly"
        onHexJumpInputChange={vi.fn()}
        onHexJump={async () => false}
        onLoadNextHexRange={vi.fn()}
        onLoadPreviousHexRange={vi.fn()}
        textPreview={null}
        imagePreview={null}
        imageMetadata={metadata}
        mediaUrl={null}
        documentPreview={null}
        selectedFile={undefined}
      />,
    );
    expect(screen.getByText('仅元数据图片')).toBeDefined();
  });

  it('shows the oversized hint instead of an image viewer', () => {
    const { container } = renderPreview({
      previewKind: 'image',
      imagePreviewOversized: true,
    });
    expect(screen.getByText('已跳过内联预览')).toBeDefined();
    expect(container.querySelector('img')).toBeNull();
  });

  it('keeps the selection prompt when no file is selected', () => {
    render(
      <FilePreviewTabs
        viewerTab="hex"
        setViewerTab={vi.fn()}
        viewer={undefined}
        previewKind={undefined}
        onHexJumpInputChange={vi.fn()}
        onHexJump={async () => false}
        onLoadNextHexRange={vi.fn()}
        onLoadPreviousHexRange={vi.fn()}
        textPreview={null}
        imagePreview={null}
        mediaUrl={null}
        documentPreview={null}
        selectedFile={undefined}
      />,
    );

    expect(screen.getByText('选择文件后显示十六进制预览')).toBeDefined();
  });
});
