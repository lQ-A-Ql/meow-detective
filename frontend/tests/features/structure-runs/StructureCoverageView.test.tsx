import { cleanup, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import i18n from '@/i18n';
import { coverageSummaryModel } from '@/features/structure-runs/coverage-summary';
import { StructureCoverageView } from '@/features/structure-runs/components/StructureCoverageView';
import { coverageSummaries } from '../../fixtures/structure-coverage';
afterEach(cleanup);

describe('coverage props rendering', () => {
  it('renders exact counts and the shared disclosure primitive', () => {
    render(
      <StructureCoverageView model={coverageSummaryModel(coverageSummaries.bytes, false, i18n.getFixedT('en'))} />,
    );
    expect(screen.getByText('18446744073709551615 bytes')).toBeInTheDocument();
    const toggle = screen.getByText('Coverage range details');
    expect(toggle.tagName).toBe('SUMMARY');
    fireEvent.click(toggle);
    expect(toggle.parentElement).toHaveAttribute('open');
    expect(screen.getByText('Offset 9007199254740992, length 1 bytes')).toBeVisible();
  });
});
