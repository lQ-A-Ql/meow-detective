import { cleanup, fireEvent, render, screen, within } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import i18n from '@/i18n';
import { coverageSummaryModel } from '@/features/structure-runs/coverage-summary';
import { StructureCoverageView } from '@/features/structure-runs/StructureCoverageView';
import { coverageSummaries, nativeVersionText } from '../../fixtures/structure-coverage';

const t = i18n.getFixedT('en');
afterEach(cleanup);

describe('coverage summary props rendering', () => {
  it('renders exact byte strings and uses the shared disclosure primitive', () => {
    const model = coverageSummaryModel(coverageSummaries.bytes, t);
    render(<StructureCoverageView model={model} />);
    const region = screen.getByRole('region', { name: 'Byte coverage' });
    expect(within(region).getByText('18446744073709551615 bytes')).toBeInTheDocument();
    expect(within(region).getByText('9007199254740993 bytes')).toBeInTheDocument();
    expect(within(region).getByText('9007199254740989 bytes')).toBeInTheDocument();
    expect(within(region).getByText('Coverage incomplete')).toBeInTheDocument();
    const toggle = within(region).getByText('Coverage range details');
    expect(toggle.tagName).toBe('SUMMARY');
    expect(toggle.parentElement?.tagName).toBe('DETAILS');
    fireEvent.click(toggle);
    expect(toggle.parentElement).toHaveAttribute('open');
    expect(within(region).getByText('Offset 9007199254740992, length 1 bytes')).toBeVisible();
  });

  it('renders verified namespace EOF and keeps the opaque version text unchanged', () => {
    render(<StructureCoverageView model={coverageSummaryModel(coverageSummaries.namespace, t)} />);
    expect(screen.getByText('Verified EOF')).toBeInTheDocument();
    expect(screen.getByText('18446744073709551615')).toBeInTheDocument();
    expect(screen.getByText(nativeVersionText)).toBeInTheDocument();
    expect(screen.queryByText('Continuation')).not.toBeInTheDocument();
    expect(screen.queryByText('Target size')).not.toBeInTheDocument();
  });

  it('renders native key and event intervals without object totals', () => {
    const view = render(<StructureCoverageView model={coverageSummaryModel(coverageSummaries.keys, t)} />);
    expect(screen.getByText('Key range coverage')).toBeInTheDocument();
    expect(screen.getByText('Key comparator')).toBeInTheDocument();
    expect(screen.queryByText('Verified objects')).not.toBeInTheDocument();
    view.rerender(<StructureCoverageView model={coverageSummaryModel(coverageSummaries.events, t)} />);
    expect(screen.getByText('Event sequence coverage')).toBeInTheDocument();
    expect(screen.getByText('Sequence 0 to 18446744073709551615 (inclusive)')).toBeInTheDocument();
    expect(screen.queryByText('Verified objects')).not.toBeInTheDocument();
  });

  it('renders the runtime classifications and unresolved text without interpreting JSON as markup', () => {
    const view = render(<StructureCoverageView model={coverageSummaryModel(coverageSummaries.runtime, t)} />);
    expect(screen.getByText('Unknown components', { selector: 'dt' })).toBeInTheDocument();
    expect(screen.getByText('Unavailable components', { selector: 'dt' })).toBeInTheDocument();
    const selectorJson = '{"selector":"<img src=x onerror=alert(1)>","start":9007199254740993}';
    const summary = {
      ...coverageSummaries.unresolved,
      coverage: { ...coverageSummaries.unresolved.coverage, selectorJson },
    };
    view.rerender(<StructureCoverageView model={coverageSummaryModel(summary, t)} />);
    expect(screen.getByText(selectorJson)).toBeInTheDocument();
    expect(view.container.querySelector('img')).toBeNull();
    expect(screen.getByText('Offset 9007199254740993, length 4096 bytes')).toBeInTheDocument();
    expect(screen.queryByText('Verified bytes')).not.toBeInTheDocument();
  });

  it('renders every coverage title and field from the selected language', () => {
    for (const language of ['en', 'zh-CN']) {
      const translate = i18n.getFixedT(language);
      for (const summary of Object.values(coverageSummaries)) {
        const model = coverageSummaryModel(summary, translate);
        const view = render(<StructureCoverageView model={model} />);
        expect(screen.getByRole('region', { name: model.title })).toBeInTheDocument();
        for (const field of model.fields) {
          expect(view.container.textContent).toContain(field.label);
          expect(view.container.textContent).toContain(field.text);
        }
        view.unmount();
      }
    }
  });
});
