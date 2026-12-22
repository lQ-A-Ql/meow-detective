import { cleanup, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import i18n from '@/i18n';
import { StructureLineageView } from '@/features/structure-runs/components/StructureLineageView';
import { lineageRows } from '@/features/structure-runs/lineage-model';
import type { useStructureTargetLineage } from '@/features/structure-runs/hooks/use-structure-target-lineage';
import { lineageEntries, lineageScope } from '../../fixtures/evidence-lineage';

const t = i18n.getFixedT('en');
afterEach(cleanup);

function state(actions: string[] = []): ReturnType<typeof useStructureTargetLineage> {
  return {
    targetId: 'target',
    model: {
      title: t('structureRun.lineage.title'),
      rows: lineageRows(lineageEntries, lineageScope, t),
      errorText: undefined,
      loadingText: undefined,
      emptyText: undefined,
      snapshot: [
        { label: 'Source relation snapshot', text: 'd'.repeat(64) },
        { label: 'Ledger high-water', text: '9007199254740993' },
      ],
      limits: [],
      labels: {
        previous: t('structureRun.lineage.previous'),
        next: t('structureRun.lineage.next'),
        reload: t('structureRun.lineage.reload'),
        reverse: t('structureRun.lineage.reverse'),
        forward: t('structureRun.lineage.forward'),
        includeExecution: t('structureRun.lineage.includeExecution'),
        hideExecution: t('structureRun.lineage.hideExecution'),
      },
      references: [{ index: 0, label: t('structureRun.lineage.versionReference', { number: 1 }) }],
      referenceIndex: 0,
      direction: 'reverse',
      includeExecution: false,
    },
    loading: false,
    hasPrevious: true,
    hasNext: true,
    select: () => undefined,
    selectReference: (index) => {
      actions.push(`reference:${index}`);
    },
    setDirection: (direction) => {
      actions.push(direction);
    },
    toggleExecution: () => {
      actions.push('execution');
    },
    previous: () => {
      actions.push('previous');
    },
    next: () => {
      actions.push('next');
    },
    reload: () => {
      actions.push('reload');
    },
  };
}

describe('source relation props rendering', () => {
  it('renders exact revisions, confidence and verification independently without opaque JSON', () => {
    const { container } = render(<StructureLineageView state={state()} />);
    expect(screen.getByText('Corroborated')).toBeInTheDocument();
    expect(screen.getByText('Verification record')).toBeInTheDocument();
    expect(screen.getByText('Byte coverage', { selector: 'dd' })).toBeInTheDocument();
    expect(screen.getAllByText('18446744073709551615').length).toBeGreaterThan(0);
    expect(screen.getAllByText('Offset 9007199254740993, length 4096 bytes').length).toBeGreaterThan(0);
    expect(container.textContent).not.toContain('private-host');
    expect(container.textContent).not.toContain('secret');
    expect(screen.getByText('Joint native recovery group')).toBeInTheDocument();
  });

  it('uses explicit backend page and optional verification controls', () => {
    const actions: string[] = [];
    render(<StructureLineageView state={state(actions)} />);
    fireEvent.click(screen.getByRole('button', { name: 'Next relation page' }));
    fireEvent.click(screen.getByRole('button', { name: 'Previous relation page' }));
    fireEvent.click(screen.getByRole('button', { name: 'Dependent results' }));
    fireEvent.click(screen.getByRole('button', { name: 'Show verification records' }));
    expect(actions).toEqual(['next', 'previous', 'forward', 'execution']);
  });

  it('shows a bounded-query expiry and starts a fresh query through its existing action', () => {
    const actions: string[] = [];
    const props = state(actions);
    props.model.errorText = t('structureRun.lineage.expired');
    render(<StructureLineageView state={props} />);
    expect(screen.getByRole('alert')).toHaveTextContent('This source relation page has expired.');
    fireEvent.click(screen.getByRole('button', { name: 'Reload source relations' }));
    expect(actions).toEqual(['reload']);
  });
});
