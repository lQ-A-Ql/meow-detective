import { cleanup, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import i18n from '@/i18n';
import { StructureGoalDiagnosticsView } from '@/features/structure-runs/components/StructureGoalDiagnosticsView';
import { goalDiagnosticRows } from '@/features/structure-runs/goal-diagnostics-model';
import type { useStructureGoalDiagnostics } from '@/features/structure-runs/hooks/use-structure-goal-diagnostics';
import {
  goalEntry,
  goalReceipt,
  goalWorkKey,
  missingAnalysisGoal,
  verifiedRangeGoal,
} from '../../fixtures/structure-goal-diagnostics';

const t = i18n.getFixedT('en');
afterEach(cleanup);

function state(actions: string[] = []): ReturnType<typeof useStructureGoalDiagnostics> {
  return {
    model: {
      title: t('structureRun.diagnostics.title'),
      rows: goalDiagnosticRows([goalEntry(verifiedRangeGoal), goalEntry(missingAnalysisGoal)], t),
      loadingText: undefined,
      emptyText: undefined,
      errorText: undefined,
      supportErrorText: undefined,
      supportLoadingText: undefined,
      supportEmptyText: undefined,
      labels: {
        moreGoals: t('structureRun.diagnostics.moreGoals'),
        support: t('structureRun.diagnostics.support'),
        moreSupport: t('structureRun.diagnostics.moreSupport'),
        previousSupport: t('structureRun.diagnostics.previousSupport'),
        refresh: t('structureRun.diagnostics.refresh'),
        work: t('structureRun.diagnostics.work'),
        evidence: t('structureRun.diagnostics.evidence'),
        noEvidence: t('structureRun.diagnostics.noEvidence'),
      },
    },
    selectedKey: undefined,
    support: {
      entries: [],
      loading: false,
      error: null,
      hasNext: false,
      hasPrevious: false,
      previous: () => {
        actions.push('previous');
      },
      next: () => {
        actions.push('next');
      },
    },
    moreGoals: false,
    loadMore: () => {
      actions.push('more');
    },
    selectSupport: () => undefined,
    reload: () => {
      actions.push('reload');
    },
  };
}

describe('goal diagnostic props rendering', () => {
  it('renders a verified range and the named analysis gap as separate outcomes', () => {
    render(<StructureGoalDiagnosticsView state={state()} />);
    expect(screen.getByText('Range read')).toBeInTheDocument();
    expect(screen.getByText('Verified')).toBeInTheDocument();
    expect(screen.getByText('Native artifact analysis')).toBeInTheDocument();
    expect(screen.getByText('More evidence required')).toBeInTheDocument();
    expect(screen.getByText('Required processor is unavailable: Native artifact processor')).toBeInTheDocument();
    expect(screen.queryByText(goalWorkKey)).not.toBeInTheDocument();
  });

  it('renders only the selected support page with explicit pagination actions', () => {
    const actions: string[] = [];
    const props = state(actions);
    props.selectedKey = props.model.rows[0].key;
    props.support.entries = [{ workKey: goalWorkKey, evidenceId: goalReceipt }];
    props.support.hasNext = true;
    props.support.hasPrevious = true;
    render(<StructureGoalDiagnosticsView state={props} />);
    expect(screen.getByText(goalWorkKey)).toBeInTheDocument();
    expect(screen.getByText(goalReceipt)).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Next support page' }));
    fireEvent.click(screen.getByRole('button', { name: 'Previous support page' }));
    expect(actions).toEqual(['next', 'previous']);
  });

  it('offers a fresh query after cursor expiry without exposing arbitrary error details', () => {
    const actions: string[] = [];
    const props = state(actions);
    props.model.errorText = t('structureRun.diagnostics.expired');
    props.moreGoals = true;
    render(<StructureGoalDiagnosticsView state={props} />);
    expect(screen.getByRole('alert')).toHaveTextContent('This diagnostic page has expired.');
    fireEvent.click(screen.getByRole('button', { name: 'Reload diagnostics' }));
    fireEvent.click(screen.getByRole('button', { name: 'More goal results' }));
    expect(actions).toEqual(['reload', 'more']);
  });
});
