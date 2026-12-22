import type { ReactNode } from 'react';
import { LoaderCircle, Power } from '@/components/icons';
import { ActionIcon } from '@/components/controls/ActionIcon';
import { SidebarIcon } from '@/components/navigation/SidebarIcon';
import { Tooltip } from '@/app/components/ui/tooltip';
import { useTranslation } from 'react-i18next';
import { Badge } from '@/app/components/ui/badge';
import { Button } from '@/app/components/ui/button';
import { ScrollArea } from '@/app/components/ui/scroll-area';
import { EmulationSettingsDialog } from './EmulationSettingsDialog';
import type { EmulationSessionView, EmulationWorkspaceModel } from '@/features/emulation/use-emulation-workspace-model';
import { formatBytes } from '@/lib/format-bytes';
import { EmulationState } from '@/types/models';
import { EMULATION_STATE_NAMES, EMULATION_GUEST_PHASE_NAMES } from '@/design/emulation';
import { ContextBar } from '@/components/layout/ContextBar';
import { WorkspaceCard } from '@/components/layout/WorkspaceCard';
import { WorkspaceFrame } from '@/components/layout/WorkspaceFrame';
import { BrandEmptyState, BrandWatermark } from '@/components/brand';
import { EmptyState } from '@/components/data-display';

interface EmulationWorkspaceProps {
  model: EmulationWorkspaceModel;
  settingsOpen: boolean;
  onSettingsOpenChange: (open: boolean) => void;
  linuxBypassOutcomePanel?: ReactNode;
}

function stateVariant(state: EmulationState): 'default' | 'secondary' | 'destructive' | 'outline' {
  if (state === EmulationState.RUNNING) return 'default';
  if (state === EmulationState.FAILED_CLEANUP_PENDING) return 'destructive';
  if (state === EmulationState.RELEASED) return 'outline';
  return 'secondary';
}

function SessionRow({
  session,
  releasing,
  onRelease,
}: {
  session: EmulationSessionView;
  releasing: boolean;
  onRelease: (sessionId: string) => Promise<void>;
}) {
  const { t } = useTranslation();
  return (
    <div className="grid min-w-[760px] grid-cols-[minmax(180px,1.4fr)_140px_120px_minmax(180px,1fr)_52px] items-center border-b border-forensics-border-light px-4 py-3 text-[12px] last:border-b-0 hover:bg-forensics-hover">
      <div className="min-w-0">
        <div className="truncate text-forensics-text" title={session.sourceName}>
          {session.sourceName}
        </div>
        <div className="mt-1 truncate font-mono text-[10px] text-forensics-muted" title={session.sessionId}>
          {session.sessionId}
        </div>
      </div>
      <Badge variant={stateVariant(session.state)}>
        {t(`emulationPage.states.${EMULATION_STATE_NAMES[session.state]}`)}
      </Badge>
      <span className="font-mono text-[11px] text-forensics-text-secondary">{formatBytes(session.logicalLength)}</span>
      <div className="min-w-0">
        <div className="truncate text-forensics-text-secondary">{t('emulationPage.controlModes.interactiveOnly')}</div>
        <div className="mt-1 truncate text-[10px] text-forensics-muted">
          {t(`emulationPage.guestPhases.${EMULATION_GUEST_PHASE_NAMES[session.guestPhase]}`)}
        </div>
        <div className="mt-1 truncate text-[10px] text-forensics-muted">
          {t(session.maintenanceMedia ? 'emulationPage.maintenance.attached' : 'emulationPage.maintenance.absent')}
        </div>
        {session.error ? (
          <div className="mt-1 truncate text-[10px] text-forensics-error-text" title={session.error}>
            {session.error}
          </div>
        ) : null}
      </div>
      <Button
        type="button"
        variant="forensicsGhost"
        size="iconSm"
        onClick={() => void onRelease(session.sessionId)}
        disabled={!session.releasable || releasing}
        title={t('emulationPage.actions.release')}
        aria-label={t('emulationPage.actions.releaseSession', { source: session.sourceName })}
      >
        {releasing ? <LoaderCircle className="animate-spin" /> : <Power />}
      </Button>
    </div>
  );
}

export function EmulationWorkspace({
  model,
  settingsOpen,
  onSettingsOpenChange,
  linuxBypassOutcomePanel,
}: EmulationWorkspaceProps) {
  const { t } = useTranslation();
  return (
    <div className="flex h-full w-full flex-1 flex-col overflow-hidden bg-forensics-base">
      {!model.hasCase && model.caseLoaded ? (
        <div className="flex flex-1 items-center justify-center p-6">
          <BrandEmptyState title={t('emulationPage.emptyCase')} className="max-w-md" />
        </div>
      ) : model.loading ? (
        <div className="flex flex-1 items-center justify-center gap-2 text-[12px] text-forensics-muted">
          <LoaderCircle className="size-4 animate-spin" />
          {t('emulationPage.loading')}
        </div>
      ) : (
        <WorkspaceFrame>
          <WorkspaceCard className="relative isolate flex min-h-0 flex-1 flex-col">
            <ContextBar className="border-b border-forensics-divider">
              <div className="min-w-0 truncate text-[11px] text-forensics-muted">
                {t('emulationPage.activeSummary', { count: model.metrics.activeCount })}
              </div>
              <div className="flex shrink-0 items-center gap-1">
                <Tooltip content={t('emulationPage.actions.settings')}>
                  <Button
                    type="button"
                    variant="forensicsGhost"
                    size="iconSm"
                    aria-label={t('emulationPage.actions.settings')}
                    onClick={() => onSettingsOpenChange(true)}
                    disabled={!model.hasCase}
                  >
                    <SidebarIcon name="settings" className="size-4" />
                  </Button>
                </Tooltip>
                <Tooltip content={t('emulationPage.actions.refresh')}>
                  <Button
                    type="button"
                    variant="forensicsGhost"
                    size="iconSm"
                    aria-label={t('emulationPage.actions.refresh')}
                    onClick={() => void model.refresh()}
                    disabled={!model.hasCase || model.refreshing}
                  >
                    <ActionIcon name="refresh" className={model.refreshing ? 'size-4 animate-spin' : 'size-4'} />
                  </Button>
                </Tooltip>
              </div>
            </ContextBar>
            <ScrollArea className="min-h-0 flex-1" viewportClassName="workspace-content flex min-h-full flex-col">
              {model.sessions.filter((session) => session.active).length === 0 ? (
                <EmptyState className="flex min-h-24 items-center justify-center rounded-ctl bg-forensics-panel-strong px-4 py-8 text-[12px] text-forensics-muted">
                  {t('emulationPage.sessions.empty')}
                </EmptyState>
              ) : (
                <div>
                  <div className="grid min-w-[760px] grid-cols-[minmax(180px,1.4fr)_140px_120px_minmax(180px,1fr)_52px] items-center border-b border-forensics-divider px-4 py-1.5 text-[10px] text-forensics-text-tertiary">
                    <span>{t('emulationPage.sessions.columns.source')}</span>
                    <span>{t('emulationPage.sessions.columns.state')}</span>
                    <span>{t('emulationPage.sessions.columns.size')}</span>
                    <span>{t('emulationPage.sessions.columns.control')}</span>
                    <span className="text-right">{t('emulationPage.sessions.columns.action')}</span>
                  </div>
                  {model.sessions
                    .filter((session) => session.active)
                    .map((session) => (
                      <SessionRow
                        key={session.sessionId}
                        session={session}
                        releasing={model.releasingSessionId === session.sessionId}
                        onRelease={model.release}
                      />
                    ))}
                </div>
              )}
              {model.metrics.activeCount === 0 ? (
                <>
                  <div className="emulation-artwork-space">
                    <BrandWatermark motif="moon-cat" className="ornament-emulation" />
                  </div>
                  <BrandWatermark motif="emulation" className="watermark-emulation" />
                </>
              ) : null}
            </ScrollArea>
          </WorkspaceCard>
        </WorkspaceFrame>
      )}
      <EmulationSettingsDialog
        model={model}
        open={settingsOpen}
        onOpenChange={onSettingsOpenChange}
        linuxBypassOutcomePanel={linuxBypassOutcomePanel}
      />
    </div>
  );
}
