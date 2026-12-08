import { create, fromBinary, toBinary } from '@bufbuild/protobuf';
import { render, screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { DataSourceCoverageSection } from '@/features/dashboard/components/DataSourceCoverageSection';
import { DataSourceSummarySchema } from '@/gen/proto/meow/sources/v1/sources_pb';
import { sourceSummary } from '@/lib/api/source-codec';

describe('DataSourceCoverageSection', () => {
  it.each([9007199254740993n, 18446744073709551615n])('displays the complete protobuf file count %s', (fileCount) => {
    const message = create(DataSourceSummarySchema, {
      id: 'source-a',
      name: 'evidence.e01',
      kind: 'e01',
      platform: 'windows',
      fileCount,
    });
    const source = sourceSummary(fromBinary(DataSourceSummarySchema, toBinary(DataSourceSummarySchema, message)));

    render(<DataSourceCoverageSection dataSources={[source]} />);

    expect(screen.getByText(`${fileCount.toString()} 文件`)).toBeVisible();
  });
});
