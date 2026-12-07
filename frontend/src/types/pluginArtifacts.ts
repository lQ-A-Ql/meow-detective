import type * as Wire from '@/gen/proto/meow/analysis/v1/plugin_pb';
import type { Projected } from '@/lib/api/analysis-projection';
export type PluginFamilyCount = Projected<Wire.PluginFamilyCount>;
export type PluginModule = Projected<Wire.PluginModule>;
export type PluginArtifactEntry = Projected<Wire.PluginArtifactEntry>;
export type PluginFamilyEntries = Projected<Wire.PluginFamilyEntries>;
export type PluginFamilyEntriesRequest = Omit<Wire.PluginFamilyRequest, '$typeName' | '$unknown'>;
