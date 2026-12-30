import { fireEvent, render, screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { NtfsTechnicalInspector } from '@/features/files/components/NtfsTechnicalInspector';
import { ntfsInspectorRuns } from '@/features/files/ntfs-inspector-runs';
import { ntfsTechnicalFile } from '../support/ntfs-technical';

describe('NTFS technical presentation', () => {
  it('shows loading only for eligible objects', () => {
    const view = render(<NtfsTechnicalInspector eligible loading />);
    expect(screen.getByText('正在读取 NTFS 技术结构…')).toBeInTheDocument();
    view.rerender(<NtfsTechnicalInspector eligible={false} loading />);
    expect(screen.queryByText('NTFS 技术结构')).not.toBeInTheDocument();
  });
  it('shows errors and delegates retry without owning IO', () => {
    const retry = vi.fn();
    render(<NtfsTechnicalInspector eligible errorText="读取失败" onRetry={retry} />);
    expect(screen.getByRole('alert')).toHaveTextContent('读取失败');
    fireEvent.click(screen.getByRole('button', { name: '重试读取' }));
    expect(retry).toHaveBeenCalledTimes(1);
  });
  it('makes unsupported capability explicit', () => {
    render(<NtfsTechnicalInspector eligible unsupported errorText="Not image-backed" onRetry={vi.fn()} />);
    expect(screen.getByRole('alert')).toHaveTextContent('当前对象不支持 NTFS 技术检查');
    expect(screen.getByText('Not image-backed')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: '重试读取' })).not.toBeInTheDocument();
  });
  it('reports the bounded structure display without implying completeness', () => {
    const technical = ntfsTechnicalFile(33);
    render(<NtfsTechnicalInspector eligible technical={technical} runs={ntfsInspectorRuns(technical)} />);
    expect(screen.getByText('已显示 32 / 33 个数据运行')).toBeInTheDocument();
    expect(screen.getAllByText('原始字节 11 01 02')).toHaveLength(32);
  });
  it('renders alternate data streams with printable text preview and truncation notice', () => {
    const technical = ntfsTechnicalFile(1);
    technical.alternateStreams = [
      {
        $typeName: 'meow.preview.ntfs.v1.AlternateStream',
        name: 'Zone.Identifier',
        size: 24n,
        allocatedSize: 24n,
        preview: new TextEncoder().encode('[ZoneTransfer]\nZoneId=3'),
        previewTruncated: false,
      },
      {
        $typeName: 'meow.preview.ntfs.v1.AlternateStream',
        name: 'Payload',
        size: 8192n,
        allocatedSize: 8192n,
        preview: new Uint8Array([0x00, 0xff, 0x10, 0xab]),
        previewTruncated: true,
      },
    ];
    render(<NtfsTechnicalInspector eligible technical={technical} runs={ntfsInspectorRuns(technical)} />);
    expect(screen.getByText('备用数据流 (2)')).toBeInTheDocument();
    expect(screen.getByText(':Zone.Identifier')).toBeInTheDocument();
    expect(screen.getByText(/\[ZoneTransfer\]/)).toBeInTheDocument();
    expect(screen.getByText(':Payload')).toBeInTheDocument();
    expect(screen.getByText('00 ff 10 ab')).toBeInTheDocument();
    expect(screen.getByText('预览已截断（4 / 8192 字节）')).toBeInTheDocument();
  });
});
