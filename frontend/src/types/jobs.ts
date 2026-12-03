export interface JobSnapshot {
  id: string;
  name: string;
  scope: string;
  progress: number;
  status: 'pending' | 'running' | 'completed' | 'failed' | 'warning' | 'cancelling' | 'cancelled';
  detail: string;
  warningCount: number;
  skippedCount: number;
  failedCount: number;
  partial: boolean;
  currentPartition?: string;
  completedPartitions?: number;
  totalPartitions?: number;
  partitionProgress?: number;
  structureRun?: import('./structureRun').StructureRunSubmissionResult;
}
export interface JobActivity extends JobSnapshot {
  warning?: import('./import').WarningItem;
  trace: import('./import').TraceItem;
}
