import { describe, expect, it } from 'vitest';
import { REPORT_ACTIONS, DEFAULT_REPORT_SCOPE } from '@/features/reports/report-config';
import { ReportStatus } from '@/gen/proto/meow/report/v1/report_pb';

describe('report history terminal actions', () => {
  it('offers saved file access only for completed reports', () => {
    expect(REPORT_ACTIONS[ReportStatus.COMPLETED]).toBe('download');
    expect(REPORT_ACTIONS[ReportStatus.RUNNING]).toBeNull();
    expect(REPORT_ACTIONS[ReportStatus.FAILED]).toBe('retry');
    expect(REPORT_ACTIONS[ReportStatus.CANCELLED]).toBe('retry');
  });

  it('selects the four structured report sections by default', () => {
    expect(DEFAULT_REPORT_SCOPE).toMatchObject({ operatingSystem: true, hardware: true, browsers: true, email: true });
  });
});
