import { WeChatWorkspace } from '@/features/analysis/components/panels/wechat/WeChatWorkspace';
import { useWeChatWorkspaceModel } from '@/features/analysis/wechat/use-wechat-workspace-model';
import type { ReceiptRef } from '@/gen/proto/meow/evidence/v1/reference_pb';

export function WeChatWorkspaceContainer({ dataSourceId, result }: { dataSourceId: string; result?: ReceiptRef }) {
  const model = useWeChatWorkspaceModel(dataSourceId, result);
  return <WeChatWorkspace model={model} />;
}
