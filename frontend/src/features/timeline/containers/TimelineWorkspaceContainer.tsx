import { useTranslation } from 'react-i18next';
import { TimelineWorkspace } from '@/features/timeline/components/TimelineWorkspace';
import { TimelineRangeSelector } from '@/features/timeline/containers/TimelineRangeSelectorContainer';
import { useTimelineWorkspaceModel } from '@/features/timeline/use-timeline-workspace-model';

export function TimelineWorkspaceContainer() {
  const { t } = useTranslation();
  const model = useTimelineWorkspaceModel();
  return (
    <TimelineWorkspace
      model={model}
      rangeSelector={
        <TimelineRangeSelector
          domainStart={model.timelineStartTs}
          domainEnd={model.timelineEndTs}
          selectedStart={model.selectedTimeStart}
          selectedEnd={model.selectedTimeEnd}
          onChange={model.selectTimeRange}
          startLabel={t('timeline.rangeSelector.start')}
          endLabel={t('timeline.rangeSelector.end')}
          rangeLabel={t('timeline.rangeSelector.label')}
        />
      }
    />
  );
}
