import { createElement } from 'react';
import { fireEvent, render, screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { AnalysisSourceSidebar } from '@/features/analysis/containers/AnalysisSourceSidebarContainer';
import type { DataSourceSummary, PluginModule } from '@/types/models';
import {
  ANALYSIS_EXTRACTION_CATEGORIES,
  type AnalysisExtractionProgressInfo,
  type ExtractionCategory,
} from '@/features/analysis/types';

const windowsSource: DataSourceSummary = {
  id: 'ds-win',
  name: 'Win10-C盘',
  kind: 'logical_directory',
  sourcePath: 'C:\\Cases\\win10',
  importedAt: '2026-06-01T10:00:00Z',
  platform: 'windows',
  partitions: [],
  warnings: [],
  linuxRootMounts: [],
};

const linuxSource: DataSourceSummary = {
  id: 'ds-linux',
  name: 'Ubuntu-Root',
  kind: 'e01',
  sourcePath: 'E:\\cases\\ubuntu.E01',
  importedAt: '2026-06-02T10:00:00Z',
  platform: 'linux',
  partitions: [],
  warnings: [],
  linuxRootMounts: [],
};

const androidSource: DataSourceSummary = {
  id: 'ds-android',
  name: 'Android-Data',
  kind: 'android_sparse',
  sourcePath: 'E:\\cases\\android.img',
  importedAt: '2026-06-03T10:00:00Z',
  platform: 'android',
  partitions: [],
  warnings: [],
  linuxRootMounts: [],
};

function pluginModule(overrides: Partial<PluginModule> = {}): PluginModule {
  return {
    pluginId: 'plugin-wechat',
    displayName: '微信',
    pluginVersion: '1.0.0',
    evidencePlatform: 'windows',
    families: [{ family: 'ChatMessages', count: 12n }],
    totalCount: 12n,
    warnings: [],
    ...overrides,
  };
}

function idleProgress(): Record<ExtractionCategory, AnalysisExtractionProgressInfo> {
  const entry: AnalysisExtractionProgressInfo = {
    label: '',
    status: 'idle',
    scannedCount: 0n,
    artifactCount: 0n,
    timelineEventCount: 0n,
    warnings: [],
  };
  return Object.fromEntries(ANALYSIS_EXTRACTION_CATEGORIES.map((category) => [category, entry])) as Record<
    ExtractionCategory,
    AnalysisExtractionProgressInfo
  >;
}

function renderSidebar(overrides: Partial<Parameters<typeof AnalysisSourceSidebar>[0]> = {}) {
  const props: Parameters<typeof AnalysisSourceSidebar>[0] = {
    dataSources: [windowsSource],
    selectedDataSourceId: windowsSource.id,
    progress: idleProgress(),
    activeWindowsTab: 'system',
    activeLinuxTab: 'overview',
    activeAndroidTab: 'device',
    onSelectDataSource: vi.fn(),
    onWindowsTabChange: vi.fn(),
    onLinuxTabChange: vi.fn(),
    onAndroidTabChange: vi.fn(),
    onSelectPluginModule: vi.fn(),
    ...overrides,
  };
  render(createElement(AnalysisSourceSidebar, props));
  return props;
}

describe('AnalysisSourceSidebar plugin group', () => {
  it('uses published Windows counts when extraction progress is absent', () => {
    renderSidebar({ windowsNodeCounts: { registry: 71n, browser: 103n, email: 2n, eventlogs: 17n } });
    expect(screen.getByText(/注册表\(71\)/)).toBeInTheDocument();
    expect(screen.getByText(/浏览器.*\(103\)/)).toBeInTheDocument();
    expect(screen.getByText(/邮件.*\(2\)/)).toBeInTheDocument();
    expect(screen.getByText(/事件.*\(17\)/)).toBeInTheDocument();
  });

  it('uses published results after an extraction completes with zero session counters', () => {
    const progress = idleProgress();
    progress.Registry = { ...progress.Registry, status: 'success', artifactCount: 0n };
    renderSidebar({ progress, windowsNodeCounts: { registry: 71n } });
    expect(screen.getByText(/注册表\(71\)/)).toBeInTheDocument();
  });

  it('renders the plugin group with module nodes and total-count badges', () => {
    renderSidebar({
      pluginModules: [pluginModule(), pluginModule({ pluginId: 'plugin-qq', displayName: 'QQ', totalCount: 3n })],
    });

    expect(screen.getByText('应用插件')).toBeDefined();
    expect(screen.getByRole('treeitem', { name: 'Win10-C盘 / 微信' }).textContent).toContain('(12)');
    expect(screen.getByRole('treeitem', { name: /QQ/ }).textContent).toContain('(3)');
  });

  it('hides plugin modules whose evidence platform does not match the source', () => {
    renderSidebar({
      pluginModules: [
        pluginModule(),
        pluginModule({ pluginId: 'plugin-bash', displayName: 'Bash 历史', evidencePlatform: 'linux' }),
      ],
    });

    expect(screen.getByRole('treeitem', { name: 'Win10-C盘 / 微信' }).textContent).toContain('(12)');
    expect(screen.queryByRole('treeitem', { name: /Bash 历史/ })).toBeNull();
  });

  it('renders linux-platform plugins under a linux data source', () => {
    renderSidebar({
      dataSources: [linuxSource],
      selectedDataSourceId: linuxSource.id,
      pluginModules: [
        pluginModule(),
        pluginModule({ pluginId: 'plugin-bash', displayName: 'Bash 历史', evidencePlatform: 'linux' }),
      ],
    });

    expect(screen.queryByText('微信(12)')).toBeNull();
    expect(screen.getByRole('treeitem', { name: /Bash 历史/ }).textContent).toContain('(12)');
  });

  it('does not render the plugin group when no module matches', () => {
    renderSidebar({ pluginModules: [] });

    expect(screen.queryByText('应用插件')).toBeNull();
  });

  it('notifies plugin selection with the plugin id', () => {
    const props = renderSidebar({ pluginModules: [pluginModule()] });

    fireEvent.click(screen.getByRole('treeitem', { name: 'Win10-C盘 / 微信' }));

    expect(props.onSelectPluginModule).toHaveBeenCalledWith('plugin-wechat');
  });

  it('renders separate Android device and package nodes', () => {
    const props = renderSidebar({
      dataSources: [androidSource],
      selectedDataSourceId: androidSource.id,
    });

    expect(screen.getByText('手机信息')).toBeDefined();
    fireEvent.click(screen.getByRole('treeitem', { name: 'Android-Data / 已安装包' }));
    expect(props.onAndroidTabChange).toHaveBeenCalledWith('packages');
  });
});
