import type { DescEnum, DescMessage, MessageShape } from '@bufbuild/protobuf';
import type { EvidenceTime } from '@/gen/proto/meow/analysis/v1/common_pb';
import type { EvidenceRef, ReceiptRef } from '@/gen/proto/meow/evidence/v1/reference_pb';
import type { AttributeObject } from '@/gen/proto/meow/common/v1/attributes_pb';
import { attributeFields } from './attributes-codec';

type ParseMessage =
  | 'SystemInfo'
  | 'Provenance'
  | 'AndroidDeviceInfo'
  | 'AndroidPackageSummary'
  | 'EvidenceSource'
  | 'EvidenceCategory'
  | 'EvidenceClassificationSummary'
  | 'RegistryExtractionSummary'
  | 'RegistryHiveOverview'
  | 'RegistryStructuredSummary'
  | 'BrowserHistorySummary'
  | 'EmailExtractionSummary'
  | 'EvtxEventSummary'
  | 'LinuxArtifactSummary'
  | 'KubernetesClusterSummary'
  | 'KubernetesClusterNode'
  | 'KubernetesClusterArtifact';
export type ParseStatusName =
  'parsed' | 'partial' | 'notParsed' | 'unavailable' | 'candidateFound' | 'notFound' | 'failed';
const REQUIRED_MESSAGE_FIELDS = [
  'provenance',
  'totals',
  'runtimeResults',
  'supportMatrix',
  'attrs',
  'benchmark',
  'security',
  'releaseScorecard',
  'runtimeSignals',
  'graphStatistics',
  'platformCoverage',
  'batchStatus',
  'notebookStats',
  'correlationStatistics',
  'evidenceRef',
] as const;
type RequiredMessageField = (typeof REQUIRED_MESSAGE_FIELDS)[number];
const requiredFields = new Set<string>([
  ...REQUIRED_MESSAGE_FIELDS,
  'generatedAt',
  'parsedAt',
  'extractedAt',
  'eventTime',
]);
const requiredTimestampMessages = new Set(['BootRecord', 'EvtxBootEvent', 'EvtxSecurityEvent', 'EvtxApplicationEvent']);
const requiredCreationTimeMessages = new Set(['RegistryValue', 'PluginArtifactEntry', 'SecurityAuditEntry']);

function requiresField(message: string, field: string): boolean {
  return (
    requiredFields.has(field) ||
    (field === 'timestamp' && requiredTimestampMessages.has(message)) ||
    (field === 'createdAt' && requiredCreationTimeMessages.has(message)) ||
    (field === 'shutdownTime' && message === 'ShutdownTime')
  );
}
type FieldValue<Name extends string, Key, Value> = Key extends
  RequiredMessageField | 'generatedAt' | 'parsedAt' | 'extractedAt'
  ? Exclude<Value, undefined>
  : Key extends 'timestamp'
    ? Name extends `meow.analysis.v1.${'BootRecord' | 'EvtxBootEvent' | 'EvtxSecurityEvent' | 'EvtxApplicationEvent'}`
      ? Exclude<Value, undefined>
      : Value
    : Key extends 'createdAt'
      ? Name extends `meow.analysis.v1.${'RegistryValue' | 'PluginArtifactEntry' | 'SecurityAuditEntry'}`
        ? Exclude<Value, undefined>
        : Value
      : Key extends 'shutdownTime'
        ? Name extends 'meow.analysis.v1.ShutdownTime'
          ? Exclude<Value, undefined>
          : Value
        : Key extends 'eventTime'
          ? Exclude<Value, undefined>
          : Value;

type RequiredKey<Name extends string, Key> = Key extends
  RequiredMessageField | 'generatedAt' | 'parsedAt' | 'extractedAt' | 'eventTime'
  ? Key
  : Key extends 'timestamp'
    ? Name extends `meow.analysis.v1.${'BootRecord' | 'EvtxBootEvent' | 'EvtxSecurityEvent' | 'EvtxApplicationEvent'}`
      ? Key
      : never
    : Key extends 'createdAt'
      ? Name extends `meow.analysis.v1.${'RegistryValue' | 'PluginArtifactEntry' | 'SecurityAuditEntry'}`
        ? Key
        : never
      : Key extends 'shutdownTime'
        ? Name extends 'meow.analysis.v1.ShutdownTime'
          ? Key
          : never
        : never;

type MessageProjection<Value, Name extends string> = {
  [Key in keyof Value as Key extends '$typeName' | '$unknown' | RequiredKey<Name, Key> ? never : Key]: EnumProjection<
    Name,
    Key,
    Value[Key]
  >;
} & {
  [Key in keyof Value as Key extends RequiredKey<Name, Key> ? Key : never]-?: EnumProjection<
    Name,
    Key,
    FieldValue<Name, Key, Value[Key]>
  >;
};

type EnumProjection<Name extends string, Key, Value> = Key extends 'publication'
  ? Name extends 'meow.common.v1.ResultOrigin'
    ? 'confirmed' | 'unconfirmed'
    : Value
  : Key extends 'status'
    ? Name extends `meow.analysis.v1.${ParseMessage}`
      ? ParseStatusName
      : Name extends 'meow.analysis.v1.KnownLimitation'
        ? 'partial' | 'unsupported' | 'notGuaranteed'
        : Name extends 'meow.analysis.v1.BenchmarkRequiredCheck'
          ? 'covered' | 'missing' | 'exceeded'
          : Name extends 'meow.analysis.v1.CorrelationFamilyCoverage'
            ? 'covered' | 'review' | 'missing'
            : Name extends `meow.analysis.v1.${'ReleaseGateEntry' | 'GovernanceRuntimeCheck' | 'GovernanceRuntimeSubcheck'}`
              ? 'passed' | 'warning' | 'blocked'
              : Value
    : Key extends 'maturity'
      ? 'ga' | 'beta' | 'experimental' | 'unsupported'
      : Key extends 'guaranteeLevel'
        ? 'guaranteed' | 'bestEffort' | 'experimental' | 'notGuaranteed'
        : Key extends 'result'
          ? Name extends 'meow.analysis.v1.VerificationChainStatus'
            ? 'passed' | 'partial' | 'pending' | 'failed'
            : Value
          : Projected<Value>;

export type Projected<Value> = Value extends EvidenceTime
  ? string
  : Value extends EvidenceRef | ReceiptRef
    ? Value
    : Value extends AttributeObject
      ? Record<string, unknown>
      : Value extends (infer Entry)[]
        ? Projected<Entry>[]
        : Value extends { $typeName: infer Name extends string }
          ? MessageProjection<Value, Name>
          : Value extends Record<string, unknown>
            ? { [Key in keyof Value]: Projected<Value[Key]> }
            : Value;

function enumName(schema: DescEnum, value: number): string {
  const item = schema.values.find((item) => item.number === value);
  if (!item || value === 0) throw new Error(`${schema.typeName} requires a defined value`);
  const prefix = schema.name.replace(/([a-z0-9])([A-Z])/g, '$1_$2').toUpperCase() + '_';
  const label = item.name.slice(prefix.length).toLowerCase();
  return label.replace(/_([a-z])/g, (_, letter: string) => letter.toUpperCase());
}

function project(schema: DescMessage, message: Record<string, unknown>): unknown {
  if (schema.typeName === 'meow.analysis.v1.EvidenceTime') return message.text;
  if (schema.typeName === 'meow.evidence.v1.EvidenceRef' || schema.typeName === 'meow.evidence.v1.ReceiptRef')
    return message;
  if (schema.typeName === 'meow.common.v1.AttributeObject') {
    return attributeFields((message as unknown as AttributeObject).fields);
  }
  return Object.fromEntries(
    schema.fields.map((field) => {
      const value = message[field.localName];
      if (value === undefined) {
        if (requiresField(schema.name, field.localName)) {
          throw new Error(`${schema.typeName}.${field.localName} is required`);
        }
        return [field.localName, undefined];
      }
      if (field.fieldKind === 'enum') return [field.localName, enumName(field.enum, value as number)];
      if (field.fieldKind === 'message') {
        return [field.localName, project(field.message, value as Record<string, unknown>)];
      }
      if (field.fieldKind === 'list' && field.listKind === 'message') {
        return [field.localName, (value as Record<string, unknown>[]).map((entry) => project(field.message, entry))];
      }
      return [field.localName, value];
    }),
  );
}

export function analysisProjection<Schema extends DescMessage>(
  schema: Schema,
  value: MessageShape<Schema>,
): Projected<MessageShape<Schema>> {
  return project(schema, value as unknown as Record<string, unknown>) as Projected<MessageShape<Schema>>;
}
