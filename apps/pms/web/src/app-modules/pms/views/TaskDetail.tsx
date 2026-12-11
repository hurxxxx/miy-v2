import { recordVisit } from '../api/pms-api';
import { useState, useCallback, useEffect } from 'react';
import {
  X,
  Maximize2,
  Minimize2,
  MoreHorizontal,
  Send,
  Loader2,
  ChevronRight,
  Archive,
  Trash2,
  Tag,
  Check,
  CheckSquare,
  Unlink,
  Paperclip,
  Download,
  FileIcon,
  LayoutTemplate,
} from 'lucide-react';
import { Badge, Button, useFeedback, usePrompt } from '@miy/ui';
import { BlockEditor, BlockViewer } from '../../../components/editor';
import type { BlockContent } from '../../../components/editor';
import { useTranslation } from 'react-i18next';
import { useAppRouteParams as useParams } from '../../../platform/app-runtime';
import {
  useAppApi,
  useAppFileApi,
} from '../../../platform/runtime/runtime-context';
import { usePmsCurrentUser } from '../../../platform/auth/current-user';
import { DateInput } from '../../../components/date/DateInput';
import {
  downloadAttachment,
  saveTaskAsTemplate,
  type PmsCustomField,
  type PmsTask,
  type PmsTaskListMember,
  type PmsMilestone,
  type PmsLabel,
  type PmsTaskListStatus,
} from '../api/pms-api';
import {
  getStatusSlugs,
  getStatusTone,
  initials,
} from './pms-constants';
import { InlineSaveError, MetaLabel, UserRolePicker } from './TaskDetailFields';
import { useTaskDetailAttachments } from './useTaskDetailAttachments';
import { TaskDetailActivityPanel } from './TaskDetailActivityPanel';
import { LinkedResources } from './LinkedResources';
import { PmsAttachmentThumbnail } from './PmsAttachmentThumbnail';
import { useNavigationDirty } from '../../../platform/runtime/navigation-state';
import { useTaskDetailChecklist } from './useTaskDetailChecklist';
import { useTaskDetailComments } from './useTaskDetailComments';
import { useTaskDetailIssueEditing } from './useTaskDetailIssueEditing';
import { useTaskDetailResources } from './useTaskDetailResources';
import { useTaskDetailSubtasks } from './useTaskDetailSubtasks';
import { CustomFieldValueEditor } from './CustomFieldValueEditor';
import { useTaskCustomFieldValues } from './useTaskCustomFieldValues';
import { apiErrorMessage } from '../../../platform/api/api-error';

const PRIORITIES = ['low', 'medium', 'high', 'critical'] as const;
const PRIORITY_LABEL_KEYS: Record<string, string> = {
  critical: 'pms.priorityCritical',
  high: 'pms.priorityHigh',
  low: 'pms.priorityLow',
  medium: 'pms.priorityMedium',
};
const RECURRENCE_OPTIONS = [
  { value: 'daily', labelKey: 'pms.taskDetail.recurrence.daily' },
  { value: 'weekly', labelKey: 'pms.taskDetail.recurrence.weekly' },
  { value: 'biweekly', labelKey: 'pms.taskDetail.recurrence.biweekly' },
  { value: 'monthly', labelKey: 'pms.taskDetail.recurrence.monthly' },
] as const;
const EMPTY_MEMBERS: PmsTaskListMember[] = [];
const EMPTY_MILESTONES: PmsMilestone[] = [];
const EMPTY_TASK_LIST_LABELS: PmsLabel[] = [];
const EMPTY_CUSTOM_FIELDS: PmsCustomField[] = [];

const selectClass = 'app-field-input min-w-0 cursor-pointer';
const disabledFieldClass = `${selectClass} disabled:cursor-not-allowed disabled:opacity-60`;
const selectOptionClass = 'bg-app-surface text-app-ink';

type TaskDetailProps = {
  task: PmsTask;
  members?: PmsTaskListMember[];
  milestones?: PmsMilestone[];
  taskListLabels?: PmsLabel[];
  taskListStatuses?: PmsTaskListStatus[];
  /** miy: the list's custom fields, shown and edited under the labels. */
  customFields?: PmsCustomField[];
  spaceName?: string | null;
  /** the previous implementation used it for linked docs (not ported); callers still pass it. */
  spaceId?: string | null;
  workspaceSlug?: string | null;
  canEdit?: boolean;
  onClose: () => void;
  onDirtyChange?: (dirty: boolean) => void;
  onUpdate?: () => void | Promise<void>;
};

export function TaskDetail(props: TaskDetailProps) {
  return <TaskDetailContent key={props.task.id} {...props} />;
}

function TaskDetailContent({
  task,
  members = EMPTY_MEMBERS,
  milestones = EMPTY_MILESTONES,
  taskListLabels = EMPTY_TASK_LIST_LABELS,
  taskListStatuses,
  customFields = EMPTY_CUSTOM_FIELDS,
  spaceName,
  workspaceSlug: workspaceSlugProp = null,
  canEdit = true,
  onClose,
  onDirtyChange,
  onUpdate,
}: TaskDetailProps) {
  const { workspaceSlug: routeWorkspaceSlug } = useParams();
  const workspaceSlug = workspaceSlugProp ?? routeWorkspaceSlug ?? null;
  const api = useAppApi();
  useEffect(() => { if (api) recordVisit(api, "task", task.id); }, [api, task.id]);
  const user = usePmsCurrentUser();
  const { t } = useTranslation('apps');
  const fileApi = useAppFileApi();
  const feedback = useFeedback();
  const { prompt, promptDialog } = usePrompt();
  const customFieldValues = useTaskCustomFieldValues({
    api,
    taskId: task.id,
    initialValues: task.custom_fields,
    onSaved: onUpdate,
    failedMessage: t('pms.customFields.errors.valueFailed'),
  });
  // miy: save this task (checklist, labels, direct subtasks) as a template of
  // its space.
  const handleSaveAsTemplate = async () => {
    if (!api) return;
    const name = await prompt({
      title: t('pms.templateSettings.saveAsTemplate'),
      description: t('pms.templateSettings.saveAsTemplateDescription'),
      defaultValue: task.title,
      placeholder: t('pms.templateSettings.name'),
      submitLabel: t('common:actions.save'),
      cancelLabel: t('common:actions.cancel'),
    });
    const trimmed = name?.trim() ?? '';
    if (!trimmed) return;
    try {
      const template = await saveTaskAsTemplate(api, task.id, trimmed);
      feedback.success(t('pms.templateSettings.saved', { name: template.name }));
    } catch (caught) {
      feedback.error(
        apiErrorMessage(caught, t('pms.templateSettings.errors.saveFailed')),
      );
    }
  };
  const {
    commitTitleChange,
    descriptionSavePending,
    handleDescriptionChange,
    issueState,
    memberNamesForIds,
    patchField,
    persistIssueUpdate,
    saveError,
    selectedAssigneeIds,
    selectedFollowerIds,
    selectedLabelIds,
    setSaveError,
    setTitleDraft,
    statusLabel,
    titleDraft,
    toggleIssueUserRole,
  } = useTaskDetailIssueEditing({
    workspaceSlug: workspaceSlug,
    canEdit,
    members,
    onUpdate,
    task,
    taskListStatuses,
    api,
    t,
  });
  const [descFullscreen, setDescFullscreen] = useState(false);
  const [labelPickerOpen, setLabelPickerOpen] = useState(false);
  const [userRolePickerOpen, setUserRolePickerOpen] = useState<
    'assignees' | 'followers' | null
  >(null);
  const [mobilePanel, setMobilePanel] = useState<'details' | 'activity'>(
    'details',
  );
  const {
    state: {
      activityLogs,
      attachments,
      checklistItems,
      comments,
      loading,
      subtasks,
    },
    loadFailed,
    retryLoad,
    setAttachments,
    setChecklistItems,
    setComments,
    setSubtasks,
  } = useTaskDetailResources({
    taskId: task.id,
    api,
    workspaceSlug,
  });
  const {
    addingSubtask,
    handleAddSubtask,
    handleArchiveSubtask,
    handleDeleteSubtask,
    handleUnlinkSubtask,
    newSubtaskTitle,
    setNewSubtaskTitle,
    setSubtaskMenuOpen,
    subtaskMenuOpen,
  } = useTaskDetailSubtasks({
    workspaceSlug: workspaceSlug,
    canEdit,
    onUpdate,
    parentTask: task,
    setSaveError,
    setSubtasks,
    taskListStatuses,
    api,
    t,
  });
  const {
    addingChecklist,
    checklistDone,
    checklistTotal,
    editingChecklistId,
    editingChecklistText,
    handleAddChecklistItem,
    handleDeleteChecklistItem,
    handleSaveChecklistEdit,
    handleToggleChecklistItem,
    newChecklistText,
    setEditingChecklistId,
    setEditingChecklistText,
    setNewChecklistText,
  } = useTaskDetailChecklist({
    workspaceSlug: workspaceSlug,
    canEdit,
    checklistItems,
    onUpdate,
    setChecklistItems,
    setSaveError,
    taskId: task.id,
    api,
    t,
  });
  const {
    dragOver,
    formatAttachmentSize,
    handleDeleteAttachment,
    handleFileUpload,
    retryableUploads,
    retryUploads,
    setDragOver,
    uploading,
  } = useTaskDetailAttachments({
    workspaceSlug: workspaceSlug,
    canEdit,
    onUpdate,
    setAttachments,
    setSaveError,
    taskId: task.id,
    api,
    t,
  });
  const {
    closeMention,
    commentDraft,
    commentSubmitting,
    handleCommentDraftChange,
    handleCommentSubmit,
    handleMentionPick,
    mentionCandidates,
    mentionOpen,
  } = useTaskDetailComments({
    workspaceSlug: workspaceSlug,
    canEdit,
    members,
    onUpdate,
    setComments,
    setSaveError,
    taskId: task.id,
    api,
    t,
  });
  // miy: report unsaved input and saves in flight (runtime.setNavigationState),
  // so the portal asks before leaving the app. the previous implementation had no leave guard.
  const dirty =
    canEdit &&
      (titleDraft.trim() !== issueState.title.trim() ||
        descriptionSavePending ||
        commentDraft.trim() !== '' ||
        commentSubmitting ||
        newChecklistText.trim() !== '' ||
        editingChecklistId !== null ||
        newSubtaskTitle.trim() !== '' ||
        uploading);
  useNavigationDirty(dirty);
  useEffect(() => onDirtyChange?.(dirty), [dirty, onDirtyChange]);
  useEffect(() => () => onDirtyChange?.(false), [onDirtyChange]);

  const handleToggleIssueArchive = useCallback(() => {
    if (!canEdit) return;
    const nextArchived = !issueState.archived;
    void persistIssueUpdate(
      { archived: nextArchived },
      (current) => ({ ...current, archived: nextArchived }),
      nextArchived
        ? t('pms.taskDetail.errors.archiveIssueFailed')
        : t('pms.taskDetail.errors.restoreIssueFailed'),
    );
  }, [canEdit, issueState.archived, persistIssueUpdate, t]);

  const handleToggleLabel = useCallback(
    (labelId: string) => {
      if (!canEdit) return;
      const nextLabelIds = selectedLabelIds.includes(labelId)
        ? selectedLabelIds.filter((id) => id !== labelId)
        : [...selectedLabelIds, labelId];
      const nextLabels = taskListLabels.filter((label) =>
        nextLabelIds.includes(label.id),
      );
      void persistIssueUpdate(
        { label_ids: nextLabelIds },
        (current) => ({ ...current, labels: nextLabels }),
        t('pms.taskDetail.errors.saveLabelsFailed'),
      );
    },
    [canEdit, persistIssueUpdate, taskListLabels, selectedLabelIds, t],
  );

  // Description fullscreen mode
  if (descFullscreen) {
    return (
      <div className="flex flex-col h-full">
        <div className="flex items-center justify-between px-6 py-3 border-b border-app-border shrink-0">
          <button
            type="button"
            onClick={() => setDescFullscreen(false)}
            className="app-text-body flex items-center gap-2 text-app-ink/60 transition-colors hover:text-app-ink"
          >
            {t('pms.taskDetail.backToTask')}
          </button>
          <span className="app-text-control text-app-ink">
            {issueState.title}
          </span>
          <Button
            variant="ghost"
            size="icon"
            onClick={() => setDescFullscreen(false)}
          >
            <Minimize2 size={16} />
          </Button>
        </div>
        <div className="flex-1 overflow-y-auto custom-scrollbar px-8 py-6 max-w-4xl mx-auto w-full">
          <h1 className="app-text-title-lg mb-6 text-app-ink">
            {issueState.title}
          </h1>
          {canEdit ? (
            <BlockEditor
              initialContent={
                issueState.description_blocks as BlockContent | undefined
              }
              onChange={handleDescriptionChange}
              placeholder={t('pms.taskDetail.startWritingPlaceholder')}
              className="[&_.bn-editor]:min-h-[400px] [&_.bn-editor]:px-1"
            />
          ) : (
            <BlockViewer
              content={
                (issueState.description_blocks as BlockContent | null) ?? []
              }
            />
          )}
        </div>
      </div>
    );
  }

  return (
    <div className="flex h-full min-w-0 flex-col overflow-hidden">
      {/* Top bar */}
      <div className="flex items-center justify-between gap-3 border-b border-app-border px-4 py-3 shrink-0 lg:px-5">
        <div className="app-text-caption flex min-w-0 items-center gap-2 text-app-ink/50">
          <span className="truncate">
            {spaceName || t('pms.spaceOverview.fallbackSpaceName')}
          </span>
          <ChevronRight size={12} />
          <span className="truncate text-app-ink/70">{issueState.title}</span>
        </div>
        <div className="flex shrink-0 items-center gap-1">
          {!canEdit ? (
            <span className="app-text-overline rounded-full border border-app-border px-2 py-1 text-app-ink/50">
              {t('pms.taskDetail.readOnly')}
            </span>
          ) : (
            <>
            <button
              type="button"
              onClick={() => void handleSaveAsTemplate()}
              className="app-text-control-sm inline-flex items-center gap-1 rounded-md border border-app-border px-2.5 py-1 text-app-ink/60 transition-colors hover:border-app-ink/30 hover:text-app-ink"
            >
              <LayoutTemplate size={13} />
              <span className="hidden sm:inline">
                {t('pms.templateSettings.saveAsTemplate')}
              </span>
            </button>
            <button
              type="button"
              onClick={handleToggleIssueArchive}
              className="app-text-control-sm rounded-md border border-app-border px-2.5 py-1 text-app-ink/60 transition-colors hover:border-app-ink/30 hover:text-app-ink"
            >
              {issueState.archived
                ? t('pms.bulk.restore')
                : t('common:actions.archive')}
            </button>
            </>
          )}
          <Button
            variant="ghost"
            size="icon"
            onClick={onClose}
            aria-label={t('common:actions.close')}
          >
            <X size={16} />
          </Button>
        </div>
      </div>

      <div
        aria-label={t('pms.taskDetail.mobileSections')}
        className="grid grid-cols-2 gap-1 border-b border-app-border bg-app-bg px-4 py-2 lg:hidden"
        role="tablist"
      >
        <button
          type="button"
          onClick={() => setMobilePanel('details')}
          aria-controls="task-detail-details-panel"
          aria-selected={mobilePanel === 'details'}
          className={`app-text-control-sm rounded-md px-3 py-2 transition-colors ${
            mobilePanel === 'details'
              ? 'bg-app-surface-hover text-app-ink'
              : 'text-app-ink/50 hover:text-app-ink'
          }`}
          role="tab"
        >
          {t('pms.taskDetail.details')}
        </button>
        <button
          type="button"
          onClick={() => setMobilePanel('activity')}
          aria-controls="task-detail-activity-panel"
          aria-selected={mobilePanel === 'activity'}
          className={`app-text-control-sm rounded-md px-3 py-2 transition-colors ${
            mobilePanel === 'activity'
              ? 'bg-app-surface-hover text-app-ink'
              : 'text-app-ink/50 hover:text-app-ink'
          }`}
          role="tab"
        >
          {t('pms.taskDetail.activity')}
        </button>
      </div>

      {/* Responsive layout: mobile tabs, desktop split view */}
      <div className="flex min-h-0 flex-1 flex-col lg:flex-row">
        {/* Left: main content */}
        <div
          id="task-detail-details-panel"
          data-testid="task-detail-details-panel"
          className={`${mobilePanel === 'details' ? 'flex' : 'hidden'} min-h-0 flex-1 flex-col overflow-y-auto custom-scrollbar lg:flex lg:border-r lg:border-app-border`}
          role="tabpanel"
        >
          <div className="mx-auto w-full max-w-3xl space-y-6 px-4 py-4 pb-[calc(1rem+env(safe-area-inset-bottom))] lg:px-8 lg:py-6">
            {/* Title */}
            <div className="flex min-w-0 flex-wrap items-start gap-2">
              {canEdit ? (
                <input
                  aria-label={t('pms.taskName')}
                  data-testid="task-detail-title"
                  className="app-text-title-lg min-w-0 flex-1 rounded-md border border-transparent bg-transparent px-1 py-0.5 text-app-ink outline-none transition-colors hover:border-app-border focus:border-app-accent focus:bg-app-surface-sidebar/40"
                  maxLength={180}
                  onBlur={() => {
                    void commitTitleChange();
                  }}
                  onChange={(event) => setTitleDraft(event.target.value)}
                  onKeyDown={(event) => {
                    if (
                      event.key === 'Enter' &&
                      !event.nativeEvent.isComposing
                    ) {
                      event.preventDefault();
                      event.currentTarget.blur();
                    }
                    if (event.key === 'Escape') {
                      setTitleDraft(issueState.title);
                      event.currentTarget.blur();
                    }
                  }}
                  value={titleDraft}
                />
              ) : (
                <h1
                  data-testid="task-detail-title"
                  className="app-text-title-lg min-w-0 flex-1 break-words text-app-ink"
                >
                  {issueState.title}
                </h1>
              )}
              {issueState.archived && (
                <span className="app-text-overline rounded-full border border-app-warning/30 bg-app-warning/10 px-2 py-0.5 text-app-warning-text">
                  {t('pms.filter.archive.archived')}
                </span>
              )}
            </div>

            {saveError ? <InlineSaveError message={saveError} /> : null}
            {loadFailed ? (
              <div className="flex flex-wrap items-center gap-2">
                <p role="alert">{t('common:feedback.requestFailedRetry')}</p>
                <Button type="button" variant="secondary" onClick={retryLoad}>
                  {t('common:actions.retry')}
                </Button>
              </div>
            ) : null}

            {/* Meta fields */}
            <div
              data-testid="task-detail-meta-grid"
              className="grid grid-cols-[88px_minmax(0,1fr)] items-center gap-x-3 gap-y-3 rounded-lg border border-app-border p-3 lg:grid-cols-[auto_1fr_auto_1fr] lg:gap-x-6 lg:rounded-none lg:border-0 lg:p-0"
            >
              <MetaLabel>{t('pms.filter.statusLabel')}</MetaLabel>
              <select
                aria-label={t('pms.filter.statusLabel')}
                value={issueState.status}
                onChange={(e) => patchField('status', e.target.value)}
                className={disabledFieldClass}
                disabled={!canEdit}
              >
                {getStatusSlugs(taskListStatuses).map((s) => (
                  <option className={selectOptionClass} key={s} value={s}>
                    {statusLabel(s)}
                  </option>
                ))}
              </select>
              <MetaLabel>{t('pms.taskDetail.assignees')}</MetaLabel>
              <UserRolePicker
                canEdit={canEdit}
                currentUserId={user?.id}
                currentUserLabel={t('pms.taskDetail.me')}
                emptyLabel={t('pms.taskDetail.unassigned')}
                isOpen={userRolePickerOpen === 'assignees'}
                label={t('pms.taskDetail.assignees')}
                members={members}
                noMatchesLabel={t('pms.taskDetail.noMatches')}
                noMembersLabel={t('pms.taskDetail.noRoleMembers')}
                onOpenChange={(open) =>
                  setUserRolePickerOpen(open ? 'assignees' : null)
                }
                onToggle={(userId) => toggleIssueUserRole('assignees', userId)}
                removeItemLabel={(name) => t('pms.removeMember', { name })}
                searchPlaceholder={t('pms.searchUser')}
                selectedIds={selectedAssigneeIds}
                selectedNames={memberNamesForIds(
                  selectedAssigneeIds,
                  issueState.assignee_names ?? [],
                )}
              />
              <MetaLabel>{t('pms.taskDetail.followers')}</MetaLabel>
              <UserRolePicker
                canEdit={canEdit}
                currentUserId={user?.id}
                currentUserLabel={t('pms.taskDetail.me')}
                emptyLabel={t('pms.taskDetail.noFollowers')}
                isOpen={userRolePickerOpen === 'followers'}
                label={t('pms.taskDetail.followers')}
                members={members}
                noMatchesLabel={t('pms.taskDetail.noMatches')}
                noMembersLabel={t('pms.taskDetail.noRoleMembers')}
                onOpenChange={(open) =>
                  setUserRolePickerOpen(open ? 'followers' : null)
                }
                onToggle={(userId) => toggleIssueUserRole('followers', userId)}
                removeItemLabel={(name) => t('pms.removeMember', { name })}
                searchPlaceholder={t('pms.searchUser')}
                selectedIds={selectedFollowerIds}
                selectedNames={memberNamesForIds(
                  selectedFollowerIds,
                  issueState.follower_names ?? [],
                )}
              />

              <MetaLabel>{t('planner.start')}</MetaLabel>
              <DateInput
                value={issueState.start_date ?? ''}
                onValueChange={(value) =>
                  patchField('start_date', value || null)
                }
                className={disabledFieldClass}
                disabled={!canEdit}
              />
              <MetaLabel>{t('pms.taskDetail.due')}</MetaLabel>
              <DateInput
                value={issueState.due_date ?? ''}
                onValueChange={(value) => patchField('due_date', value || null)}
                className={disabledFieldClass}
                disabled={!canEdit}
              />
              <MetaLabel>{t('pms.taskDetail.completedDate')}</MetaLabel>
              <DateInput
                aria-label={t('pms.taskDetail.completedDate')}
                value={issueState.completed_date ?? ''}
                onValueChange={(value) =>
                  patchField('completed_date', value || null)
                }
                className={disabledFieldClass}
                disabled={!canEdit}
              />

              <MetaLabel>{t('pms.filter.priorityLabel')}</MetaLabel>
              <select
                aria-label={t('pms.filter.priorityLabel')}
                value={issueState.priority}
                onChange={(e) => patchField('priority', e.target.value)}
                className={disabledFieldClass}
                disabled={!canEdit}
              >
                {PRIORITIES.map((p) => (
                  <option className={selectOptionClass} key={p} value={p}>
                    {t(PRIORITY_LABEL_KEYS[p])}
                  </option>
                ))}
              </select>
              <MetaLabel>{t('pms.filter.milestoneLabel')}</MetaLabel>
              <select
                aria-label={t('pms.filter.milestoneLabel')}
                value={issueState.milestone_id ?? ''}
                onChange={(e) =>
                  patchField('milestone_id', e.target.value || null)
                }
                className={disabledFieldClass}
                disabled={!canEdit}
              >
                <option className={selectOptionClass} value="">
                  {t('common:empty.none')}
                </option>
                {milestones.map((m) => (
                  <option className={selectOptionClass} key={m.id} value={m.id}>
                    {m.title}
                  </option>
                ))}
              </select>

              <MetaLabel>{t('pms.taskDetail.repeat')}</MetaLabel>
              <select
                aria-label={t('pms.taskDetail.repeat')}
                value={issueState.recurrence_rule ?? ''}
                onChange={(e) =>
                  patchField('recurrence_rule', e.target.value || null)
                }
                className={disabledFieldClass}
                disabled={!canEdit}
              >
                <option className={selectOptionClass} value="">
                  {t('common:empty.none')}
                </option>
                {RECURRENCE_OPTIONS.map((option) => (
                  <option
                    className={selectOptionClass}
                    key={option.value}
                    value={option.value}
                  >
                    {t(option.labelKey)}
                  </option>
                ))}
              </select>
              <MetaLabel>{t('pms.bulk.labelsLabel')}</MetaLabel>
              <div className="relative min-w-0 lg:col-span-3">
                <button
                  type="button"
                  onClick={() => {
                    if (!canEdit) return;
                    setLabelPickerOpen((prev) => !prev);
                  }}
                  className={`flex min-h-[28px] w-full flex-wrap items-center gap-1 rounded px-1 py-0.5 text-left transition-colors ${
                    canEdit ? 'hover:bg-app-surface-hover/50' : 'cursor-default'
                  }`}
                  disabled={!canEdit}
                >
                  {selectedLabelIds.length > 0 ? (
                    selectedLabelIds.map((id) => {
                      const label = taskListLabels.find((l) => l.id === id);
                      return label ? (
                        <span
                          key={id}
                          className="app-text-caption inline-flex items-center rounded px-2 py-0.5 font-medium text-white"
                          style={{ backgroundColor: label.color }}
                        >
                          {label.name}
                        </span>
                      ) : null;
                    })
                  ) : (
                    <span className="app-text-body flex items-center gap-1 text-app-ink/40">
                      <Tag size={12} />
                      {canEdit
                        ? t('pms.taskDetail.addLabelsPlaceholder')
                        : t('pms.taskDetail.noLabels')}
                    </span>
                  )}
                </button>
                {labelPickerOpen && canEdit && (
                  <>
                    <button
                      aria-label={t('common:actions.close')}
                      type="button"
                      className="fixed inset-0 z-10"
                      onClick={() => setLabelPickerOpen(false)}
                    />
                    <div className="absolute left-0 top-8 z-20 w-48 bg-app-bg border border-app-border rounded-lg shadow-xl py-1">
                      {taskListLabels.length === 0 ? (
                        <p className="app-text-caption px-3 py-2 text-app-ink/40">
                          {t('pms.taskDetail.noLabelsInList')}
                        </p>
                      ) : (
                        taskListLabels.map((label) => (
                          <button
                            type="button"
                            key={label.id}
                            onClick={() => handleToggleLabel(label.id)}
                            className="app-text-body flex w-full items-center gap-2 px-3 py-1.5 text-app-ink transition-colors hover:bg-app-surface-hover"
                          >
                            <span
                              className="size-3 rounded-full shrink-0"
                              style={{ backgroundColor: label.color }}
                            />
                            <span className="flex-1 text-left">
                              {label.name}
                            </span>
                            {selectedLabelIds.includes(label.id) && (
                              <Check size={12} className="text-app-accent" />
                            )}
                          </button>
                        ))
                      )}
                    </div>
                  </>
                )}
              </div>
            </div>

            {customFields.length > 0 ? (
              <section
                aria-label={t('pms.customFields.heading')}
                className="space-y-2"
                data-testid="task-detail-custom-fields"
              >
                <h3 className="app-text-overline text-app-ink/50">
                  {t('pms.customFields.heading')}
                </h3>
                <div className="grid grid-cols-[88px_minmax(0,1fr)] items-center gap-x-3 gap-y-3 lg:grid-cols-[auto_1fr_auto_1fr] lg:gap-x-6">
                  {customFields.map((field) => (
                    <div className="contents" key={field.id}>
                      <MetaLabel>{field.name}</MetaLabel>
                      <CustomFieldValueEditor
                        disabled={!canEdit}
                        field={field}
                        members={members}
                        onCommit={(value) =>
                          customFieldValues.save(field.id, value)
                        }
                        value={customFieldValues.values[field.id]}
                      />
                    </div>
                  ))}
                </div>
                {customFieldValues.error ? (
                  <InlineSaveError message={customFieldValues.error} />
                ) : null}
              </section>
            ) : null}

            <hr className="border-app-border" />

            {/* Description with fullscreen button */}
            <div className="space-y-2">
              <div className="flex items-center justify-between gap-2">
                <h3 className="app-text-title-md text-app-ink">
                  {t('pms.description')}
                </h3>
                <div className="flex shrink-0 items-center gap-1">
                  <Button
                    variant="ghost"
                    size="icon"
                    onClick={() => setDescFullscreen(true)}
                    title={t('pms.taskDetail.fullScreen')}
                  >
                    <Maximize2 size={14} />
                  </Button>
                </div>
              </div>
              <div className="rounded-lg border border-app-border overflow-hidden">
                {canEdit ? (
                  <BlockEditor
                    initialContent={
                      issueState.description_blocks as BlockContent | undefined
                    }
                    onChange={handleDescriptionChange}
                    placeholder={t('pms.descriptionPlaceholder')}
                    className="[&_.bn-editor]:min-h-[120px] [&_.bn-editor]:px-3 [&_.bn-editor]:py-2"
                  />
                ) : (
                  <div className="px-3 py-2">
                    <BlockViewer
                      content={
                        (issueState.description_blocks as BlockContent | null) ??
                        []
                      }
                    />
                  </div>
                )}
              </div>
            </div>

            <hr className="border-app-border" />

            {/* Checklist */}
            <div className="space-y-2">
              <div className="flex items-center gap-2">
                <CheckSquare size={14} className="text-app-ink/50" />
                <h3 className="app-text-title-md text-app-ink">
                  {t('pms.taskDetail.checklist')}
                  {checklistTotal > 0 && (
                    <span className="text-app-ink/40 font-normal ml-1">
                      ({checklistDone}/{checklistTotal})
                    </span>
                  )}
                </h3>
              </div>

              {checklistTotal > 0 && (
                <>
                  <div className="h-1.5 overflow-hidden rounded-full bg-app-border">
                    <div
                      className="h-full bg-app-success rounded-full transition-all duration-300"
                      style={{
                        width: `${checklistTotal > 0 ? (checklistDone / checklistTotal) * 100 : 0}%`,
                      }}
                    />
                  </div>
                  <div className="border border-app-border rounded-lg">
                    {checklistItems.map((ci) => (
                      <div
                        key={ci.id}
                        className="flex items-center gap-3 px-3 py-2 border-b border-app-border last:border-b-0 hover:bg-app-surface-hover/50 transition-colors group first:rounded-t-lg last:rounded-b-lg"
                      >
                        <input
                          aria-label={ci.text}
                          type="checkbox"
                          checked={ci.completed}
                          onChange={() => handleToggleChecklistItem(ci)}
                          disabled={!canEdit}
                          className="size-3.5 shrink-0 cursor-pointer rounded border-app-border accent-app-accent"
                        />
                        {editingChecklistId === ci.id ? (
                          <input
                            aria-label={t('pms.taskDetail.checklist')}
                            type="text"
                            value={editingChecklistText}
                            onChange={(e) =>
                              setEditingChecklistText(e.target.value)
                            }
                            onKeyDown={(e) => {
                              if (
                                e.key === 'Enter' &&
                                !e.nativeEvent.isComposing
                              ) {
                                e.preventDefault();
                                handleSaveChecklistEdit(ci.id);
                              }
                              if (e.key === 'Escape')
                                setEditingChecklistId(null);
                            }}
                            onBlur={() => {
                              if (canEdit) {
                                void handleSaveChecklistEdit(ci.id);
                              }
                            }}
                            className="app-text-body flex-1 border-b border-app-accent bg-transparent py-0.5 text-app-ink focus:outline-none"
                          />
                        ) : (
                          <button
                            type="button"
                            className={`app-text-body flex-1 bg-transparent p-0 text-left ${canEdit ? 'cursor-pointer' : 'cursor-default'} ${ci.completed ? 'line-through text-app-ink/40' : 'text-app-ink'}`}
                            disabled={!canEdit}
                            onClick={() => {
                              if (!canEdit) return;
                              setEditingChecklistId(ci.id);
                              setEditingChecklistText(ci.text);
                            }}
                          >
                            {ci.text}
                          </button>
                        )}
                        {canEdit ? (
                          <button
                            type="button"
                            onClick={() => {
                              void handleDeleteChecklistItem(ci.id);
                            }}
                            className="opacity-0 group-hover:opacity-100 text-app-ink/30 hover:text-app-danger-text transition-all p-0.5 rounded"
                            title={t('common:actions.delete')}
                            aria-label={t('common:actions.delete')}
                          >
                            <X size={13} />
                          </button>
                        ) : null}
                      </div>
                    ))}
                  </div>
                </>
              )}

              <div className="flex items-center gap-2">
                <input
                  aria-label={t('pms.taskDetail.addChecklistPlaceholder')}
                  type="text"
                  value={newChecklistText}
                  onChange={(e) => setNewChecklistText(e.target.value)}
                  onKeyDown={(e) => {
                    if (
                      e.key === 'Enter' &&
                      !e.nativeEvent.isComposing &&
                      newChecklistText.trim()
                    ) {
                      e.preventDefault();
                      handleAddChecklistItem();
                    }
                  }}
                  placeholder={
                    canEdit
                      ? t('pms.taskDetail.addChecklistPlaceholder')
                      : t('pms.taskDetail.checklistReadOnly')
                  }
                  className="app-text-body flex-1 border-b border-transparent bg-transparent py-1 text-app-ink placeholder:text-app-ink/40 transition-colors focus:border-app-accent focus:outline-none"
                  disabled={!canEdit}
                />
                {canEdit && newChecklistText.trim() && (
                  <Button
                    variant="ghost"
                    size="icon"
                    onClick={handleAddChecklistItem}
                    disabled={addingChecklist}
                  >
                    <Send size={14} />
                  </Button>
                )}
              </div>
            </div>

            <hr className="border-app-border" />

            {/* Subtasks */}
            <div className="space-y-2">
              <h3 className="app-text-title-md text-app-ink">
                {t('pms.taskDetail.subtasks')}{' '}
                {subtasks.length > 0 && (
                  <span className="text-app-ink/40 font-normal">
                    ({subtasks.length})
                  </span>
                )}
              </h3>

              {subtasks.length > 0 && (
                <div className="border border-app-border rounded-lg">
                  {subtasks.map((sub) => (
                    <div
                      key={sub.id}
                      className="flex items-center gap-3 px-3 py-2 border-b border-app-border last:border-b-0 hover:bg-app-surface-hover/50 transition-colors group relative first:rounded-t-lg last:rounded-b-lg"
                    >
                      <input
                        aria-label={sub.title}
                        type="checkbox"
                        checked={sub.status === 'done'}
                        readOnly
                        className="size-3.5 cursor-pointer rounded border-app-border accent-app-accent"
                      />
                      <span
                        className={`app-text-body flex-1 ${sub.status === 'done' ? 'line-through text-app-ink/40' : 'text-app-ink'}`}
                      >
                        {sub.title}
                      </span>
                      <Badge tone={getStatusTone(sub.status, taskListStatuses)}>
                        {statusLabel(sub.status)}
                      </Badge>
                      {sub.assignee_name && (
                        <div className="flex size-5 items-center justify-center rounded-full bg-app-info text-[8px] font-bold text-white">
                          {initials(sub.assignee_name)}
                        </div>
                      )}
                      {/* ··· context menu */}
                      {canEdit ? (
                        <div className="relative">
                          <button
                            type="button"
                            onClick={(e) => {
                              e.stopPropagation();
                              setSubtaskMenuOpen((prev) =>
                                prev === sub.id ? null : sub.id,
                              );
                            }}
                            className="opacity-0 group-hover:opacity-100 text-app-ink/30 hover:text-app-ink transition-all p-0.5 rounded"
                            title={t('pms.taskDetail.moreOptions')}
                            aria-label={t('pms.taskDetail.moreOptions')}
                          >
                            <MoreHorizontal size={14} />
                          </button>
                          {subtaskMenuOpen === sub.id && (
                            <>
                              <button
                                aria-label={t('common:actions.close')}
                                type="button"
                                className="fixed inset-0 z-10"
                                onClick={() => setSubtaskMenuOpen(null)}
                              />
                              <div className="app-text-body absolute right-0 top-full z-20 w-36 rounded-lg border border-app-border bg-app-bg py-1 shadow-xl">
                                <button
                                  type="button"
                                  onClick={(e) => {
                                    e.stopPropagation();
                                    void handleUnlinkSubtask(sub.id);
                                    setSubtaskMenuOpen(null);
                                  }}
                                  className="flex items-center gap-2 w-full px-3 py-1.5 text-app-ink/70 hover:bg-app-surface-hover hover:text-app-ink transition-colors"
                                >
                                  <Unlink size={13} />
                                  {t('pms.taskDetail.unlink')}
                                </button>
                                <button
                                  type="button"
                                  onClick={(e) => {
                                    e.stopPropagation();
                                    void handleArchiveSubtask(sub.id);
                                  }}
                                  className="flex items-center gap-2 w-full px-3 py-1.5 text-app-ink/70 hover:bg-app-surface-hover hover:text-app-ink transition-colors"
                                >
                                  <Archive size={13} />
                                  {t('common:actions.archive')}
                                </button>
                                <hr className="border-app-border my-1" />
                                <button
                                  type="button"
                                  onClick={(e) => {
                                    e.stopPropagation();
                                    void handleDeleteSubtask(sub.id);
                                  }}
                                  className="flex items-center gap-2 w-full px-3 py-1.5 text-app-danger-text hover:bg-app-surface-hover hover:text-app-danger transition-colors"
                                >
                                  <Trash2 size={13} />
                                  {t('common:actions.delete')}
                                </button>
                              </div>
                            </>
                          )}
                        </div>
                      ) : null}
                    </div>
                  ))}
                </div>
              )}

              <div className="flex items-center gap-2">
                <input
                  aria-label={t('pms.taskDetail.addSubtaskPlaceholder')}
                  type="text"
                  value={newSubtaskTitle}
                  onChange={(e) => setNewSubtaskTitle(e.target.value)}
                  onKeyDown={(e) => {
                    if (
                      e.key === 'Enter' &&
                      !e.nativeEvent.isComposing &&
                      newSubtaskTitle.trim()
                    ) {
                      e.preventDefault();
                      handleAddSubtask();
                    }
                  }}
                  placeholder={
                    canEdit
                      ? t('pms.taskDetail.addSubtaskPlaceholder')
                      : t('pms.taskDetail.subtasksReadOnly')
                  }
                  className="app-text-body flex-1 border-b border-transparent bg-transparent py-1 text-app-ink placeholder:text-app-ink/40 transition-colors focus:border-app-accent focus:outline-none"
                  disabled={!canEdit}
                />
                {canEdit && newSubtaskTitle.trim() && (
                  <Button
                    variant="ghost"
                    size="icon"
                    onClick={handleAddSubtask}
                    disabled={addingSubtask}
                  >
                    <Send size={14} />
                  </Button>
                )}
              </div>
            </div>

            <hr className="border-app-border" />

            {/* Attachments */}
            <div className="space-y-2">
              <div className="flex items-center gap-2">
                <Paperclip size={14} className="text-app-ink/50" />
                <h3 className="app-text-title-md text-app-ink">
                  {t('pms.taskDetail.attachments')}
                </h3>
                <span className="app-text-caption text-app-ink/40">
                  {attachments.length}
                </span>
              </div>

              {attachments.length > 0 && (
                <div className="space-y-1">
                  {attachments.map((att) => {
                    const isImage = att.content_type.startsWith('image/');
                    return (
                      <div
                        key={att.id}
                        className="flex items-center gap-3 py-1.5 px-2 rounded-md hover:bg-app-surface-hover group transition-colors"
                      >
                        {isImage ? (
                          <PmsAttachmentThumbnail
                            attachmentId={att.id}
                            filename={att.filename}
                            className="size-8 rounded border border-app-border object-cover"
                          />
                        ) : (
                          <div className="flex size-8 items-center justify-center rounded border border-app-border bg-app-surface-sidebar">
                            <FileIcon size={14} className="text-app-ink/40" />
                          </div>
                        )}
                        <div className="flex-1 min-w-0">
                          <p className="app-text-body truncate text-app-ink">
                            {att.filename}
                          </p>
                          <p className="app-text-micro text-app-ink/40">
                            {formatAttachmentSize(att.size_bytes)}
                            {' · '}
                            {att.uploaded_by_name}
                          </p>
                        </div>
                        <button
                          type="button"
                          onClick={() => {
                            downloadAttachment(fileApi, att).catch(
                              (error: unknown) =>
                                setSaveError(
                                  error instanceof Error && error.message
                                    ? error.message
                                    : t('pms.attachmentPreviewFailed'),
                                ),
                            );
                          }}
                          aria-label={t('pms.taskDetail.downloadAttachment', {
                            filename: att.filename,
                          })}
                          className="opacity-0 group-hover:opacity-100 text-app-ink/40 hover:text-app-ink transition-all"
                        >
                          <Download size={14} />
                        </button>
                        {canEdit ? (
                          <button
                            type="button"
                            onClick={() => {
                              void handleDeleteAttachment(att.id);
                            }}
                            className="opacity-0 group-hover:opacity-100 text-app-ink/40 hover:text-app-danger-text transition-all"
                            aria-label={t('common:actions.delete')}
                          >
                            <Trash2 size={14} />
                          </button>
                        ) : null}
                      </div>
                    );
                  })}
                </div>
              )}

              <label
                aria-label={
                  canEdit
                    ? t('pms.taskDetail.clickOrDragToUpload')
                    : t('pms.taskDetail.attachmentsReadOnly')
                }
                onDragOver={
                  canEdit
                    ? (e) => {
                        e.preventDefault();
                        setDragOver(true);
                      }
                    : undefined
                }
                onDragLeave={canEdit ? () => setDragOver(false) : undefined}
                onDrop={
                  canEdit
                    ? (e) => {
                        e.preventDefault();
                        if (e.dataTransfer.files.length) {
                          void handleFileUpload(e.dataTransfer.files);
                        }
                      }
                    : undefined
                }
                className={`app-text-body rounded-lg border-2 border-dashed py-4 text-center transition-colors ${
                  canEdit
                    ? dragOver
                      ? 'cursor-pointer border-app-accent bg-app-accent/5 text-app-accent'
                      : 'cursor-pointer border-app-border text-app-ink/40 hover:border-app-ink/30'
                    : 'cursor-default border-app-border text-app-ink/30'
                }`}
              >
                {uploading ? (
                  <Loader2
                    size={16}
                    className="animate-spin mx-auto text-app-accent"
                  />
                ) : (
                  <span>
                    {canEdit
                      ? dragOver
                        ? t('pms.taskDetail.dropToUpload')
                        : t('pms.taskDetail.clickOrDragToUpload')
                      : t('pms.taskDetail.attachmentsReadOnly')}
                  </span>
                )}
                <input
                  aria-label={t('pms.taskDetail.attachments')}
                  type="file"
                  multiple
                  className="hidden"
                  disabled={!canEdit || uploading}
                  onChange={(e) => {
                    if (e.target.files?.length) {
                      void handleFileUpload(e.target.files);
                      e.target.value = '';
                    }
                  }}
                />
              </label>
              {canEdit && retryableUploads.length > 0 ? (
                <Button variant="secondary" disabled={uploading} onClick={retryUploads}>
                  {t('pms.taskDetail.retryAttachments', { count: retryableUploads.length })}
                </Button>
              ) : null}
            </div>
            <LinkedResources scope="task" ownerId={task.id} canEdit={canEdit} />
          </div>
        </div>

        <TaskDetailActivityPanel
          activityLogs={activityLogs}
          canEdit={canEdit}
          commentDraft={commentDraft}
          commentSubmitting={commentSubmitting}
          comments={comments}
          isVisible={mobilePanel === 'activity'}
          loading={loading}
          mentionCandidates={mentionCandidates}
          mentionOpen={mentionOpen}
          members={members}
          onCloseMention={closeMention}
          onCommentDraftChange={handleCommentDraftChange}
          onCommentSubmit={handleCommentSubmit}
          onMentionPick={handleMentionPick}
        />
      </div>
      {promptDialog}
    </div>
  );
}
