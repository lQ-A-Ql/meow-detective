import { create } from '@bufbuild/protobuf';
import { describe, expect, it } from 'vitest';
import {
  AppSettingsSchema,
  ResourceProfile,
  ImportAnalysisMode,
  GetSettingsResponseSchema,
  SaveSettingsRequestSchema,
} from '@/gen/proto/meow/application/settings/v1/settings_pb';
import { ErrorCategory } from '@/gen/proto/meow/common/v1/error_pb';
import { decodeProto, encodeProto, protobufValue } from '@/lib/api/protobuf';
import { analysisModes, resourceProfiles, settingsValue } from '@/lib/api/settings-codec';
import { parsePositiveByteLimit } from '@/lib/settings';

describe('settings Protobuf boundary', () => {
  it('preserves uint64 byte limits and explicit optional worker counts', () => {
    const message = create(AppSettingsSchema, {
      caseRoot: 'D:/cases',
      resourceProfile: ResourceProfile.STANDARD,
      importAnalysisMode: ImportAnalysisMode.BUDGETED_CONTENT,
      maxInlineImagePreviewBytes: 9_007_199_254_740_993n,
      maxInlineMediaPreviewBytes: 18_446_744_073_709_551_615n,
      maxImportWorkers: 4,
    });
    const encoded = encodeProto(GetSettingsResponseSchema, { result: { case: 'value', value: message } });
    const settings = settingsValue(protobufValue(decodeProto(GetSettingsResponseSchema, encoded).result));
    expect(settings.maxInlineImagePreviewBytes).toBe(9_007_199_254_740_993n);
    expect(settings.maxInlineMediaPreviewBytes).toBe(18_446_744_073_709_551_615n);
    expect(settings.maxImportWorkers).toBe(4);
    expect(settings.maxAnalysisWorkers).toBeUndefined();
    expect(settings.importAnalysisMode).toBe('budgetedContent');
    const input = encodeProto(SaveSettingsRequestSchema, {
      settings: {
        ...settings,
        importAnalysisMode: analysisModes[settings.importAnalysisMode],
        resourceProfile: resourceProfiles[settings.resourceProfile],
        activeResourcePolicy: undefined,
      },
    });
    expect(decodeProto(SaveSettingsRequestSchema, input).settings).toEqual(message);
  });

  it('requires a known analysis mode and preserves typed protocol failures', () => {
    expect(() => settingsValue(create(AppSettingsSchema))).toThrow('mode');
    expect(() => settingsValue(create(AppSettingsSchema, { importAnalysisMode: 999 as ImportAnalysisMode }))).toThrow(
      'mode',
    );
    const response = decodeProto(
      GetSettingsResponseSchema,
      encodeProto(GetSettingsResponseSchema, {
        result: {
          case: 'error',
          value: { code: 'INVALID_INPUT', category: ErrorCategory.VALIDATION, message: 'invalid directory' },
        },
      }),
    );
    expect(() => protobufValue(response.result)).toThrow();
  });

  it('separates next-start request from active resource observations and rejects unknown profiles', () => {
    const value = settingsValue(
      create(AppSettingsSchema, {
        importAnalysisMode: ImportAnalysisMode.METADATA_ONLY,
        resourceProfile: ResourceProfile.WORKSTATION,
        activeResourcePolicy: {
          profile: ResourceProfile.STANDARD,
          rootBytes: 1610612736n,
          residentTargetBytes: 2147483648n,
        },
      }),
    );
    expect(value.resourceProfile).toBe('workstation');
    expect(value.activeResourcePolicy?.profile).toBe('standard');
    expect(
      settingsValue(create(AppSettingsSchema, { importAnalysisMode: ImportAnalysisMode.METADATA_ONLY }))
        .resourceProfile,
    ).toBe('standard');
    expect(() =>
      settingsValue(
        create(AppSettingsSchema, {
          importAnalysisMode: ImportAnalysisMode.METADATA_ONLY,
          resourceProfile: 999 as ResourceProfile,
        }),
      ),
    ).toThrow('profile');
  });

  it('parses byte limits without passing through JavaScript numbers', () => {
    expect(parsePositiveByteLimit('9007199254740993')).toBe(9_007_199_254_740_993n);
    expect(parsePositiveByteLimit('18446744073709551615')).toBe(18_446_744_073_709_551_615n);
    for (const value of ['', '0', '-1', '1.5', '1e10', '18446744073709551616']) {
      expect(parsePositiveByteLimit(value)).toBeNull();
    }
  });
});
