import fs from 'node:fs';
import path from 'node:path';
import ts from 'typescript';
import { describe, expect, expectTypeOf, it } from 'vitest';
import { COMMANDS } from '@/lib/api/commands';
import type { StorageRangePlan, StorageRangePlanRequest } from '@/types/models';

const apiPath = path.resolve(process.cwd(), 'src/lib/api/infrastructure.ts');

describe('storage range API', () => {
  it('forwards decimal text in the request envelope and returns the IPC result directly', () => {
    const source = ts.createSourceFile(apiPath, fs.readFileSync(apiPath, 'utf8'), ts.ScriptTarget.Latest, true);
    const declaration = source.statements.find(
      (statement): statement is ts.FunctionDeclaration =>
        ts.isFunctionDeclaration(statement) && statement.name?.text === 'getStorageRangePlan',
    );
    expect(declaration).toBeDefined();
    expect(declaration?.parameters).toHaveLength(1);
    expect(declaration?.parameters[0].name.getText(source)).toBe('request');
    expect(declaration?.parameters[0].type?.getText(source)).toBe('StorageRangePlanRequest');
    expect(declaration?.type?.getText(source)).toBe('Promise<StorageRangePlan>');
    expect(declaration?.body?.statements).toHaveLength(1);
    const statement = declaration?.body?.statements[0];
    expect(statement && ts.isReturnStatement(statement)).toBe(true);
    if (!statement || !ts.isReturnStatement(statement) || !statement.expression) {
      throw new Error('Storage range API must return the IPC request');
    }
    expect(ts.isCallExpression(statement.expression)).toBe(true);
    if (!ts.isCallExpression(statement.expression)) {
      throw new Error('Storage range API must call apiClient.request');
    }
    const call = statement.expression;
    expect(call.expression.getText(source)).toBe('apiClient.request');
    expect(call.arguments).toHaveLength(2);
    expect(call.arguments[0].getText(source)).toBe('COMMANDS.infrastructure.GET_STORAGE_RANGE_PLAN');
    const payload = call.arguments[1];
    expect(ts.isObjectLiteralExpression(payload)).toBe(true);
    if (!ts.isObjectLiteralExpression(payload)) {
      throw new Error('Storage range API must provide the request envelope');
    }
    expect(payload.properties).toHaveLength(1);
    expect(ts.isShorthandPropertyAssignment(payload.properties[0])).toBe(true);
    expect(payload.properties[0].name?.getText(source)).toBe('request');
    expect(COMMANDS.infrastructure.GET_STORAGE_RANGE_PLAN).toBe('get_storage_range_plan');
  });

  it('retains decimal u64 values and the complete plan JSON string across serialization', () => {
    expectTypeOf<StorageRangePlanRequest['start']>().toEqualTypeOf<string>();
    expectTypeOf<StorageRangePlanRequest['length']>().toEqualTypeOf<string>();
    expectTypeOf<StorageRangePlan['sourceRevision']>().toEqualTypeOf<string>();
    expectTypeOf<StorageRangePlan['planJson']>().toEqualTypeOf<string>();
    const request: StorageRangePlanRequest = {
      sourceId: 'registered-source',
      start: '9007199254740993',
      length: '18446744073709551615',
    };
    const response: StorageRangePlan = {
      sourceId: request.sourceId,
      sourceRevision: '18446744073709551615',
      planJson:
        '{"viewId":"view","targetId":"target","rootOperationId":"root","operations":[{"id":"root","viewId":"view","outputSpace":"physical_byte","outputRange":{"start":9007199254740993,"length":4096},"operation":{"kind":"read_backing_range","backing":{"capture":{"source":{"caseId":"case","sourceId":"registered-source","revision":18446744073709551615},"acquisitionId":"capture"},"instanceId":"instance","changeToken":"change"},"range":{"start":9007199254740993,"length":4096}}}]}',
    };
    expect(JSON.parse(JSON.stringify({ request }))).toEqual({ request });
    const restored = JSON.parse(JSON.stringify(response)) as StorageRangePlan;
    expect(restored).toEqual(response);
    expect(restored.planJson).toBe(response.planJson);
    expect(Object.keys(restored).sort()).toEqual(['planJson', 'sourceId', 'sourceRevision']);
  });
});
