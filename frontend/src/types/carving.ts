import type { CarvedArtifact as WireCarvedArtifact } from '@/gen/proto/meow/carving/tasks/v1/tasks_pb';
import type { CarvedArtifactPage as WirePage } from '@/gen/proto/meow/carving/actions/v1/actions_pb';

export type { CarvedRange, CarvedExport } from '@/gen/proto/meow/carving/actions/v1/actions_pb';
export type CarvedArtifact = Omit<WireCarvedArtifact, 'sha256'> & { sha256: string };
export type CarvedArtifactPage = Omit<WirePage, 'items'> & { items: CarvedArtifact[] };
