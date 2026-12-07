import { LoaderCircle, RefreshCw } from '@/components/icons';
import { ActionIcon } from '@/components/controls/ActionIcon';
import { Tooltip } from '@/app/components/ui/tooltip';
import { useTranslation } from 'react-i18next';
import { Button } from '@/app/components/ui/button';
import type { WeChatLoadState } from '@/features/analysis/wechat/types';

export function WeChatLoadFooter({ state }: { state: WeChatLoadState }) {
  const { t } = useTranslation();
  if (state.total === 0n && !state.failed) return null;
  return (
    <div className="flex min-h-9 items-center justify-between gap-3 border-t border-forensics-line bg-forensics-panel px-3 py-1.5 text-[11px]">
      <span className="font-mono text-forensics-muted">
        {t('wechatWorkspace.loaded', { loaded: state.loaded, total: state.total })}
      </span>
      {state.failed ? (
        <Tooltip content={t('wechatWorkspace.retry')}>
          <Button aria-label={t('wechatWorkspace.retry')} variant="forensicsGhost" size="xs" onClick={state.retry}>
            <ActionIcon name="refresh" />
          </Button>
        </Tooltip>
      ) : state.hasMore ? (
        <Button shape="pill" variant="forensicsGhost" size="xs" disabled={state.loadingMore} onClick={state.loadMore}>
          {state.loadingMore ? <LoaderCircle className="animate-spin" /> : <RefreshCw />}
          {t(state.loadingMore ? 'wechatWorkspace.loadingMore' : 'wechatWorkspace.loadMore')}
        </Button>
      ) : null}
    </div>
  );
}
