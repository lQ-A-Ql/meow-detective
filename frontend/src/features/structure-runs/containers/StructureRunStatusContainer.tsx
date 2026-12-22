import { useState } from 'react';
import { StructureRunStatusView } from '../components/StructureRunStatusView';
import { useStructureRunStatus } from '../hooks/use-structure-run-status';

export function StructureRunStatusContainer({ runId }: { runId: string }) {
  const [expanded, setExpanded] = useState(false);
  const model = useStructureRunStatus(runId, expanded);
  return <StructureRunStatusView model={model} expanded={expanded} onExpandedChange={setExpanded} />;
}
