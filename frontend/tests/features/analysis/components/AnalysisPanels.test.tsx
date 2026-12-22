import { createElement } from 'react';
import { create } from '@bufbuild/protobuf';
import { render, screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import {
  SystemInfoPanel,
  BrowserHistoryPanel,
  EvidenceClassificationPanel,
  FileClassificationBoard,
  AnalysisReportPanel,
  AnalysisExtractionProgress,
  AnalysisEmptyState,
  AnalysisErrorBanner,
  AnalysisLoadingPanel,
  AnalysisHeader,
} from '@/features/analysis/components/panels';
import { EmailExtractionPanel } from '@/features/analysis/containers/EmailExtractionPanelContainer';
import { RegistryExtractionPanelContainer as RegistryExtractionPanel } from '@/features/analysis/containers/RegistryExtractionPanelContainer';
import { FileClassificationBoardSchema } from '@/gen/proto/meow/analysis/classification/v1/classification_pb';
import { ParseStatus } from '@/gen/proto/meow/analysis/v1/common_pb';
import { EvidenceClassificationSummarySchema } from '@/gen/proto/meow/analysis/v1/system_pb';
import { analysisProjection } from '@/lib/api/analysis-projection';
import { fileReferenceMessage } from '../../../support/file-reference-message';

describe('AnalysisPanels sub-components', () => {
  describe('SystemInfoPanel', () => {
    it('renders fallback when no data is provided', () => {
      render(createElement(SystemInfoPanel, { systemInfo: undefined }));
      expect(screen.getByText('系统信息暂不可用。')).toBeDefined();
      expect(screen.getAllByText('不可用').length).toBeGreaterThan(0);
    });

    it('renders parsed system info fields', () => {
      const systemInfo = {
        computerName: 'FORENSICS-PC',
        osVersion: 'Windows 11',
        buildNumber: '22631.3155',
        registeredOwner: 'admin',
        timezone: 'UTC+8',
        installDate: '2025-01-15',
        networkAdapters: [{ name: 'Ethernet', macAddress: 'AA:BB:CC:DD:EE:FF', ipAddresses: ['192.168.1.1'] }],
        bootHistory: [],
        status: 'parsed' as const,
        warnings: [],
        provenance: [],
        fieldProvenance: [],
      };
      render(createElement(SystemInfoPanel, { systemInfo }));
      expect(screen.getByText('FORENSICS-PC')).toBeDefined();
      expect(screen.getByText('Windows 11')).toBeDefined();
      expect(screen.getByText('22631.3155')).toBeDefined();
      expect(screen.getByText('Ethernet')).toBeDefined();
      expect(screen.getByText(/AA:BB:CC:DD:EE:FF/)).toBeDefined();
    });
  });

  describe('BrowserHistoryPanel', () => {
    it('renders empty state when no summary is provided', () => {
      render(createElement(BrowserHistoryPanel, { summary: undefined }));
      expect(screen.getByText('浏览器记录暂不可用。')).toBeDefined();
    });

    it('renders visit data when summary is provided', () => {
      const summary = {
        status: 'parsed' as const,
        visitTotal: 1n,
        downloadTotal: 0n,
        cookieTotal: 0n,
        sessionTotal: 0n,
        passwordTotal: 0n,
        extensionTotal: 0n,
        generatedAt: '2026-06-01T10:00:00Z',
        warnings: [],
        visits: [
          {
            artifactId: 'v1',
            fileId: 'f1',
            sourcePath: '/path',
            browser: 'Chrome',
            profile: 'Default',
            url: 'https://example.com',
            title: 'Example',
            visitTime: '2026-06-01T10:00:00Z',
            visitCount: 1n,
          },
        ],
        downloads: [],
        cookies: [],
        sessions: [],
        passwords: [],
        extensions: [],
      };
      render(createElement(BrowserHistoryPanel, { summary }));
      expect(screen.getByText('Example')).toBeDefined();
      expect(screen.getAllByText('Chrome').length).toBeGreaterThan(0);
    });
  });

  describe('EmailExtractionPanel', () => {
    it('renders empty state when no summary is provided', () => {
      render(createElement(EmailExtractionPanel, { summary: undefined }));
      expect(screen.getByText('邮件提取结果暂不可用。')).toBeDefined();
    });
  });

  describe('RegistryExtractionPanel', () => {
    it('renders empty state when no summary is provided', () => {
      render(createElement(RegistryExtractionPanel, { summary: undefined }));
      expect(screen.getByText('注册表提取结果暂不可用。')).toBeDefined();
    });

    it('renders sub-tabs', () => {
      render(createElement(RegistryExtractionPanel, { summary: undefined }));
      expect(screen.getByText('用户账户')).toBeDefined();
      expect(screen.getByText('用户活动')).toBeDefined();
      expect(screen.getByText('网络配置')).toBeDefined();
      expect(screen.getByText('软件列表')).toBeDefined();
      expect(screen.getByText('USB 设备')).toBeDefined();
      expect(screen.getByText('原始键值')).toBeDefined();
    });
  });

  describe('EvidenceClassificationPanel', () => {
    it('renders empty state when no summary is provided', () => {
      render(createElement(EvidenceClassificationPanel, { summary: undefined }));
      expect(screen.getByText('未发现证据语义分类数据。')).toBeDefined();
    });

    it('preserves uint64 candidate and artifact counts', () => {
      const fileCount = 18446744073709551615n;
      const artifactCount = 9007199254740993n;
      const summary = analysisProjection(
        EvidenceClassificationSummarySchema,
        create(EvidenceClassificationSummarySchema, {
          status: ParseStatus.PARSED,
          generatedAt: { text: '2026-12-07T00:00:00Z' },
          totals: { categoryCount: 1n, candidateFileCount: fileCount, totalSize: fileCount, artifactCount },
          categories: [
            {
              category: 'Documents',
              displayName: '文档',
              status: ParseStatus.PARSED,
              fileCount,
              totalSize: fileCount,
              artifactCount,
              confidence: 1,
            },
          ],
        }),
      );

      render(createElement(EvidenceClassificationPanel, { summary }));

      expect(screen.getByText('18446744073709551615 个')).toBeVisible();
      expect(screen.getByText('9007199254740993 条')).toBeVisible();
    });
  });

  describe('FileClassificationBoard', () => {
    it('renders empty state when no board data', () => {
      render(createElement(FileClassificationBoard, { board: undefined, onSelect: vi.fn() }));
      expect(screen.getByText('文件分类数据暂不可用。')).toBeDefined();
    });

    it('renders groups and subcategory rows', () => {
      render(
        createElement(FileClassificationBoard, {
          onSelect: vi.fn(),
          board: create(FileClassificationBoardSchema, {
            status: 'parsed',
            generatedAt: '2026-07-24T00:00:00Z',
            totalFiles: 1n,
            totalSize: 4n,
            magicClassifiedCount: 1n,
            metadataClassifiedCount: 0n,
            warnings: [],
            groups: [
              {
                category: 'documents',
                displayName: '文档',
                fileCount: 1n,
                totalSize: 4n,
                subcategories: [
                  {
                    name: 'PDF 文档',
                    fileCount: 1n,
                    totalSize: 4n,
                    truncated: false,
                    files: [
                      {
                        name: 'doc.pdf',
                        path: '[P3]/x/doc.pdf',
                        size: 4n,
                        evidenceRef: fileReferenceMessage('f1'),
                        magicType: 'PDF',
                        classificationSource: 'magic',
                      },
                    ],
                  },
                ],
              },
            ],
          }),
        }),
      );
      expect(screen.getByText('文档')).toBeDefined();
      expect(screen.getByText('PDF 文档')).toBeDefined();
      expect(screen.getByText('doc.pdf')).toBeDefined();
    });

    it.each([9007199254740993n, 18446744073709551615n])('preserves the group and subcategory count %s', (fileCount) => {
      const board = create(FileClassificationBoardSchema, {
        status: 'parsed',
        generatedAt: '2026-12-07T00:00:00Z',
        totalFiles: fileCount,
        totalSize: fileCount,
        magicClassifiedCount: fileCount,
        groups: [
          {
            category: 'documents',
            displayName: '文档',
            fileCount,
            totalSize: fileCount,
            subcategories: [
              {
                name: '文本文件',
                fileCount,
                totalSize: fileCount,
                truncated: true,
                files: [
                  {
                    evidenceRef: fileReferenceMessage('text-1'),
                    name: 'a.txt',
                    path: '[P1]/a.txt',
                    size: 1n,
                    classificationSource: 'magic',
                  },
                ],
              },
            ],
          },
        ],
      });

      render(createElement(FileClassificationBoard, { board, onSelect: () => undefined }));

      expect(screen.getAllByText(new RegExp(`^${fileCount.toString()} 个 · `))).toHaveLength(2);
      expect(screen.getByText('a.txt')).toBeVisible();
    });
  });

  describe('AnalysisReportPanel', () => {
    it('renders download button', () => {
      render(createElement(AnalysisReportPanel, { pending: false, onDownload: () => {} }));
      expect(screen.getByText('生成分析报告')).toBeDefined();
      expect(screen.getByRole('button', { name: '导出报告' })).toBeDefined();
    });
  });

  describe('AnalysisExtractionProgress', () => {
    it('renders nothing when progress is undefined', () => {
      const { container } = render(createElement(AnalysisExtractionProgress, { progress: undefined }));
      expect(container.firstChild).toBeNull();
    });

    it('renders progress info when provided', () => {
      const progress = {
        label: 'Registry',
        status: 'success' as const,
        scannedCount: 10n,
        artifactCount: 5n,
        timelineEventCount: 3n,
        warnings: [],
      };
      render(createElement(AnalysisExtractionProgress, { progress }));
      expect(screen.getByText('Registry')).toBeDefined();
      expect(screen.getByText('scanned=10')).toBeDefined();
      expect(screen.getByText('artifacts=5')).toBeDefined();
      expect(screen.getByText('timeline=3')).toBeDefined();
    });

    it('renders the real processed-to-total ratio instead of a fixed running value', () => {
      render(
        createElement(AnalysisExtractionProgress, {
          progress: {
            label: 'Linux journal',
            status: 'running',
            scannedCount: 414n,
            artifactCount: 120n,
            timelineEventCount: 42n,
            warnings: [],
            totalCandidateCount: 749n,
            processedCandidateCount: 414n,
          },
        }),
      );

      expect(screen.getByText('414/749 (55%)')).toBeDefined();
      expect(screen.queryByText('50%')).toBeNull();
    });
  });

  describe('AnalysisEmptyState', () => {
    it('renders empty state message', () => {
      render(createElement(AnalysisEmptyState));
      expect(screen.getByText('请先创建或打开案件')).toBeDefined();
      expect(screen.queryByRole('button', { name: /加载演示案件/ })).toBeNull();
    });
  });

  describe('AnalysisErrorBanner', () => {
    it('renders error message and retry button', () => {
      render(createElement(AnalysisErrorBanner, { message: 'Something failed', onRetry: () => {} }));
      expect(screen.getByText('Something failed')).toBeDefined();
      expect(screen.getByRole('button', { name: '重试' })).toBeDefined();
    });
  });

  describe('AnalysisLoadingPanel', () => {
    it('renders loading text', () => {
      render(createElement(AnalysisLoadingPanel, { text: '正在加载...' }));
      expect(screen.getByText('正在加载...')).toBeDefined();
    });
  });

  describe('AnalysisHeader', () => {
    it('renders the refresh action without a manual source-analysis run action', () => {
      render(
        createElement(AnalysisHeader, {
          loading: false,
          hasCase: false,
          onRefresh: () => {},
        }),
      );
      expect(screen.queryByRole('button', { name: /运行分析/ })).toBeNull();
      expect(screen.queryByRole('button', { name: /加载演示案件/ })).toBeNull();
      expect(screen.getByRole('button', { name: /刷新/ })).toBeDefined();
      expect(screen.queryByRole('button', { name: /运行分析/ })).toBeNull();
    });

    it('asks for a data source before running source-bound analysis', () => {
      render(
        createElement(AnalysisHeader, {
          loading: false,
          hasCase: true,
          onRefresh: () => {},
        }),
      );
      expect(screen.getByRole('button', { name: /刷新/ }).hasAttribute('disabled')).toBe(true);
      expect(screen.queryByRole('button', { name: /运行分析/ })).toBeNull();
    });

    it('shows source-bound analysis notice once a data source is selected', () => {
      render(
        createElement(AnalysisHeader, {
          loading: false,
          hasCase: true,
          onRefresh: () => {},
          selectedDataSourceId: 'ds-1',
        }),
      );
      expect(screen.getByRole('button', { name: /刷新/ }).hasAttribute('disabled')).toBe(false);
      expect(screen.queryByRole('button', { name: /运行分析/ })).toBeNull();
    });
  });
});
