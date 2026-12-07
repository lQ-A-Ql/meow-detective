export {
  EntryType as NotebookEntryType,
  EntryStatus as NotebookEntryStatus,
} from '@/gen/proto/meow/notebook/v1/notebook_pb';
export type { Entry as NotebookEntry, Entry as NotebookEntryListItem } from '@/gen/proto/meow/notebook/v1/notebook_pb';
export type { Citation as EvidenceCitation, CitationTarget } from '@/gen/proto/meow/notebook/citations/v1/citations_pb';
export type { InvestigationStep } from '@/gen/proto/meow/notebook/steps/v1/steps_pb';

export interface NotebookStats {
  entryCount: number;
  citationCount: number;
}
