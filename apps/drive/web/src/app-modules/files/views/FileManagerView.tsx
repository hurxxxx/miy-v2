import { useTranslation } from 'react-i18next';
import {
  Download,
  Eye,
  File,
  FileUp,
  Folder,
  FolderInput,
  FolderPlus,
  History,
  Home,
  Loader2,
  Lock,
  Pencil,
  RefreshCw,
  Share2,
  Trash2,
  X,
} from 'lucide-react';
import { Button, ContentState, FormMessage, StatusSlot } from '@miy/ui';

import { cn } from '../../../lib/utils';
import {
  type FileIngressBlockReason,
  type FileFolderItem,
  type FileItem,
  type FileVisibility,
} from '../api/files-api';
import {
  FileVersionsDialog,
  MoveItemsDialog,
  RenameFileDialog,
} from './FileActionDialogs';
import { FileImagePreviewDialog } from './FileImagePreviewDialog';
import {
  formatFileSize,
  formatFileUpdatedAt,
  isPreviewableImageFile,
} from './file-manager-view-model';
import {
  useFileManagerController,
  type BulkAction,
} from './useFileManagerController';

/**
 * the previous implementation apps/web/src/app-modules/files/views/FileManagerView.tsx: the same
 * header, breadcrumbs, visibility controls, drop zone, selection bar, tiles
 * and folder dialog. Not ported: the RAG status badge and the corpus ingress
 * access dialog (RAG is out of scope). Added (보강): rename, move and
 * versions of a file, moving folders and the selection.
 */
const INGEST_BLOCK_NOTICE_KEYS = {
  parent_manage_required: 'files.ingestBlocked.parentManageRequired',
  workspace_access_required: 'files.ingestBlocked.workspaceAccessRequired',
} as const satisfies Record<FileIngressBlockReason, string>;

export function FileManagerView({ spaceId }: { spaceId: string }) {
  const controller = useFileManagerController(spaceId);
  return <FileManagerViewContent controller={controller} />;
}

function FileManagerViewContent({
  controller,
}: {
  controller: ReturnType<typeof useFileManagerController>;
}) {
  const { t, i18n } = useTranslation(['apps', 'common']);
  const {
    allVisibleSelected,
    browse,
    bulkAction,
    busyId,
    canIngest,
    currentFolder,
    downloadBatch,
    draggingFiles,
    effectiveUploadVisibility,
    folderError,
    fileInputRef,
    files,
    filteredSelection,
    folderDialog,
    folderName,
    folders,
    folderVisibility,
    handleBulkDelete,
    handleBulkDownload,
    handleDeleteFile,
    handleDeleteFolder,
    handleDownload,
    handleDragEnter,
    handleDragLeave,
    handleDragOver,
    handleDrop,
    handleFileChange,
    handleFolderSubmit,
    handleMove,
    handlePreview,
    handleRename,
    hasActiveUploads,
    imagePreview,
    ingestBlockReason,
    isEmpty,
    load,
    loadError,
    loadState,
    moveDialog,
    navigateToFolder,
    openCreateFolder,
    openEditFolder,
    openMoveSelected,
    previewBusyId,
    renameTarget,
    resumeDownloadBatch,
    savingFolder,
    selectedCount,
    selectedVisibleSize,
    setAllVisibleSelected,
    setFileSelected,
    setFolderDialog,
    setFolderName,
    setFolderSelected,
    setFolderVisibility,
    setImagePreview,
    setMoveDialog,
    setRenameTarget,
    setUploadVisibility,
    setVersionsTarget,
    spaceId,
    stopDownloadBatch,
    timeZone,
    uploadNewVersion,
    uploadVisibility,
    versionsTarget,
    workspaceName,
  } = controller;
  const visibleTitle = currentFolder?.name ?? t('files.title');
  const allFolders = browse?.all_folders ?? [];
  const pendingDownload = downloadBatch?.remaining[0];
  const ingestBlockNotice = ingestBlockReason
    ? t(INGEST_BLOCK_NOTICE_KEYS[ingestBlockReason])
    : null;

  return (
    <div
      className="flex h-full min-h-0 flex-col bg-app-bg"
      onDragEnter={handleDragEnter}
      onDragLeave={handleDragLeave}
      onDragOver={handleDragOver}
      onDrop={handleDrop}
    >
      <header className="border-b border-app-border bg-app-bg px-5 py-4">
        <div className="flex flex-col gap-3 lg:flex-row lg:items-center lg:justify-between">
          <div className="min-w-0">
            <div className="flex items-center gap-2 text-app-ink/60">
              <FolderOpenIcon />
              <span className="app-text-overline">{workspaceName}</span>
            </div>
            <h1 className="app-text-title mt-1 truncate text-app-ink">
              {visibleTitle}
            </h1>
            <Breadcrumbs
              breadcrumbs={browse?.breadcrumbs ?? []}
              onSelect={navigateToFolder}
              rootLabel={t('files.sidebar.root')}
            />
          </div>

          <div className="flex flex-wrap items-center gap-2">
            {currentFolder ? (
              <VisibilityReadOnlyControl
                label={t('files.fields.inheritedVisibility')}
                value={effectiveUploadVisibility}
              />
            ) : (
              <VisibilityControl
                label={t('files.fields.uploadVisibility')}
                onChange={setUploadVisibility}
                value={uploadVisibility}
              />
            )}
            <button
              type="button"
              onClick={() => void load()}
              className="inline-flex h-9 items-center gap-2 rounded-md border border-app-border px-3 app-text-control text-app-ink transition-colors hover:bg-app-surface-hover"
            >
              <RefreshCw size={16} />
              {t('files.actions.refresh')}
            </button>
            <button
              type="button"
              onClick={openCreateFolder}
              disabled={!canIngest}
              className="inline-flex h-9 items-center gap-2 rounded-md border border-app-border px-3 app-text-control text-app-ink transition-colors hover:bg-app-surface-hover disabled:cursor-not-allowed disabled:opacity-60 disabled:hover:bg-transparent"
            >
              <FolderPlus size={16} />
              {t('files.actions.newFolder')}
            </button>
            <button
              type="button"
              onClick={() => fileInputRef.current?.click()}
              disabled={!canIngest || hasActiveUploads}
              className="inline-flex h-9 items-center gap-2 rounded-md bg-app-accent px-3 app-text-control text-app-accent-fg transition-opacity disabled:cursor-not-allowed disabled:opacity-60"
            >
              {hasActiveUploads ? (
                <Loader2 size={16} className="animate-spin" />
              ) : (
                <FileUp size={16} />
              )}
              {t('files.actions.upload')}
            </button>
            <input
              ref={fileInputRef}
              type="file"
              multiple
              disabled={!canIngest}
              className="hidden"
              onChange={(event) => void handleFileChange(event)}
              aria-label={t('files.actions.upload')}
            />
          </div>
        </div>

        {currentFolder?.can_manage ? (
          <div className="mt-3 flex flex-wrap gap-2">
            <button
              type="button"
              onClick={() => openEditFolder(currentFolder)}
              className="inline-flex h-8 items-center gap-2 rounded-md border border-app-border px-2.5 app-text-control-sm text-app-ink transition-colors hover:bg-app-surface-hover"
            >
              <Pencil size={14} />
              {t('files.actions.editFolder')}
            </button>
            <button
              type="button"
              onClick={() =>
                setMoveDialog({ fileIds: [], folderIds: [currentFolder.id] })
              }
              className="inline-flex h-8 items-center gap-2 rounded-md border border-app-border px-2.5 app-text-control-sm text-app-ink transition-colors hover:bg-app-surface-hover"
            >
              <FolderInput size={14} />
              {t('drive.actions.move')}
            </button>
            <button
              type="button"
              onClick={() => void handleDeleteFolder(currentFolder)}
              disabled={busyId === currentFolder.id}
              className="inline-flex h-8 items-center gap-2 rounded-md border border-app-danger/30 px-2.5 app-text-control-sm text-app-danger transition-colors hover:bg-app-danger/10 disabled:opacity-60"
            >
              <Trash2 size={14} />
              {t('files.actions.deleteFolder')}
            </button>
          </div>
        ) : null}
      </header>

      <StatusSlot
        announce="polite"
        className="mx-5 mt-4 app-text-body-sm"
        message={browse ? loadError : null}
        size="compact"
        tone="error"
      />

      <StatusSlot
        className="mx-5 mt-4 app-text-body-sm"
        message={ingestBlockNotice}
        size="compact"
        tone="info"
      />

      <main
        className="relative min-h-0 flex-1 overflow-y-auto p-5"
        aria-label={t('files.dropUpload.ariaLabel')}
        aria-busy={hasActiveUploads}
      >
        {canIngest && draggingFiles ? (
          <div className="pointer-events-none absolute inset-5 z-20 flex items-center justify-center rounded-md border-2 border-dashed border-app-accent bg-app-bg/85 text-app-ink shadow-sm backdrop-blur-sm">
            <div className="flex flex-col items-center gap-2 text-center">
              <span className="flex size-12 items-center justify-center rounded-md bg-app-accent text-app-accent-fg">
                <FileUp size={24} />
              </span>
              <span className="app-text-body font-semibold">
                {t('files.dropUpload.title')}
              </span>
              <span className="app-text-body-sm text-app-ink/60">
                {t('files.dropUpload.description', {
                  visibility: t(
                    `files.visibility.${effectiveUploadVisibility}`,
                  ),
                })}
              </span>
            </div>
          </div>
        ) : null}

        {loadError && !browse ? (
          <ContentState kind="error" size="fill" title={loadError} />
        ) : null}

        {!loadError || browse ? (
          <>
            {selectedCount > 0 ? (
              <BulkActionBar
                allVisibleSelected={allVisibleSelected}
                busyAction={bulkAction}
                downloadPending={downloadBatch !== null}
                onDelete={() => void handleBulkDelete()}
                onDownload={() => void handleBulkDownload()}
                onMove={openMoveSelected}
                onSelectAll={setAllVisibleSelected}
                selectedCount={selectedCount}
                selectedSize={selectedVisibleSize}
              />
            ) : null}

            {downloadBatch ? (
              <div className="mb-3 flex flex-wrap items-center justify-between gap-3 rounded-md border border-app-border bg-app-surface px-3 py-2">
                <div className="min-w-0">
                  <p role="status">
                    {t('drive.bulkDownload.progress', { sent: downloadBatch.sent, total: downloadBatch.total })}
                  </p>
                  {bulkAction === null && pendingDownload ? (
                    <p className="break-all text-app-ink/70">
                      {t('drive.bulkDownload.paused', { path: pendingDownload.path })}
                    </p>
                  ) : null}
                </div>
                <div className="flex flex-wrap gap-2">
                  {bulkAction === null ? (
                    <>
                      {pendingDownload?.downloadUrl && (
                        <Button onClick={() => resumeDownloadBatch('check')}>{t('drive.bulkDownload.checkAgain')}</Button>
                      )}
                      <Button onClick={() => resumeDownloadBatch('retry')}>{t('drive.bulkDownload.retry')}</Button>
                      <Button onClick={() => resumeDownloadBatch('skip')}>{t('drive.bulkDownload.skip')}</Button>
                    </>
                  ) : null}
                  <Button onClick={stopDownloadBatch}>{t('drive.bulkDownload.stop')}</Button>
                </div>
              </div>
            ) : null}

            {loadState === 'loading' && !browse ? (
              <div className="flex h-64 items-center justify-center text-app-ink/55">
                <Loader2 size={24} className="animate-spin" />
              </div>
            ) : null}

            {isEmpty ? (
              <div className="flex h-64 items-center justify-center rounded-md border border-dashed border-app-border">
                <span className="app-text-body text-app-ink/55">
                  {t('files.empty')}
                </span>
              </div>
            ) : null}

            {!isEmpty ? (
              <div className="grid grid-cols-[repeat(auto-fill,minmax(180px,1fr))] gap-3">
                {folders.map((folder) => (
                  <FolderTile
                    key={folder.id}
                    busy={busyId === folder.id}
                    folder={folder}
                    onDelete={() => void handleDeleteFolder(folder)}
                    onEdit={() => openEditFolder(folder)}
                    onMove={() =>
                      setMoveDialog({ fileIds: [], folderIds: [folder.id] })
                    }
                    onOpen={() => navigateToFolder(folder.id)}
                    onSelectedChange={(checked) =>
                      setFolderSelected(folder.id, checked)
                    }
                    selected={filteredSelection.folderIds.has(folder.id)}
                  />
                ))}
                {files.map((file) => (
                  <FileTile
                    key={file.id}
                    busy={busyId === file.id}
                    canPreview={isPreviewableImageFile(file)}
                    file={file}
                    formatDate={(value) =>
                      formatFileUpdatedAt(value, i18n.language, timeZone)
                    }
                    onDelete={() => void handleDeleteFile(file)}
                    onDownload={() => void handleDownload(file)}
                    onMove={() =>
                      setMoveDialog({ fileIds: [file.id], folderIds: [] })
                    }
                    onPreview={() => void handlePreview(file)}
                    onRename={() => setRenameTarget(file)}
                    onVersions={() => setVersionsTarget(file)}
                    onSelectedChange={(checked) =>
                      setFileSelected(file.id, checked)
                    }
                    previewing={previewBusyId === file.id}
                    selected={filteredSelection.fileIds.has(file.id)}
                    t={t}
                  />
                ))}
              </div>
            ) : null}
          </>
        ) : null}
      </main>

      {renameTarget ? (
        <RenameFileDialog
          file={renameTarget}
          onClose={() => setRenameTarget(null)}
          onSubmit={(name) => handleRename(renameTarget, name)}
        />
      ) : null}
      {moveDialog ? (
        <MoveItemsDialog
          folders={allFolders}
          onClose={() => setMoveDialog(null)}
          onSubmit={(target) => handleMove(moveDialog, target)}
          selection={moveDialog}
        />
      ) : null}
      {versionsTarget ? (
        <FileVersionsDialog
          file={versionsTarget}
          onClose={() => setVersionsTarget(null)}
          onUploadVersion={(picked) => {
            uploadNewVersion(versionsTarget, picked);
            setVersionsTarget(null);
          }}
          spaceId={spaceId}
          timeZone={timeZone}
        />
      ) : null}

      {folderDialog ? (
        <FolderDialog
          error={folderError}
          folderName={folderName}
          folderVisibility={folderVisibility}
          mode={folderDialog.mode}
          onClose={() => setFolderDialog(null)}
          onNameChange={setFolderName}
          onSubmit={() => void handleFolderSubmit()}
          onVisibilityChange={setFolderVisibility}
          saving={savingFolder}
          visibilityMode={
            folderDialog.mode === 'edit'
              ? 'locked'
              : currentFolder
                ? 'inherited'
                : 'editable'
          }
        />
      ) : null}
      {imagePreview ? (
        <FileImagePreviewDialog
          file={imagePreview.file}
          onClose={() => setImagePreview(null)}
          url={imagePreview.url}
        />
      ) : null}
    </div>
  );
}

function FolderOpenIcon() {
  return <Folder size={18} />;
}

function BulkActionBar({
  allVisibleSelected,
  busyAction,
  downloadPending,
  onDelete,
  onDownload,
  onMove,
  onSelectAll,
  selectedCount,
  selectedSize,
}: {
  allVisibleSelected: boolean;
  busyAction: BulkAction;
  downloadPending: boolean;
  onDelete: () => void;
  onDownload: () => void;
  onMove: () => void;
  onSelectAll: (checked: boolean) => void;
  selectedCount: number;
  selectedSize: number;
}) {
  const { t } = useTranslation('apps');
  return (
    <div className="mb-3 flex flex-wrap items-center justify-between gap-3 rounded-md border border-app-border bg-app-surface px-3 py-2">
      <label className="inline-flex min-w-0 items-center gap-2 app-text-body-sm text-app-ink">
        <input
          type="checkbox"
          checked={allVisibleSelected}
          onChange={(event) => onSelectAll(event.currentTarget.checked)}
          className="size-4 rounded border-app-border accent-app-accent"
        />
        <span className="truncate">
          {t(
            selectedSize > 0
              ? 'files.selection.summaryWithSize'
              : 'files.selection.summary',
            {
              count: selectedCount,
              size: formatFileSize(selectedSize),
            },
          )}
        </span>
      </label>
      <div className="flex shrink-0 items-center gap-2">
        <button
          type="button"
          onClick={onDownload}
          disabled={busyAction !== null || downloadPending}
          className="inline-flex h-8 items-center gap-2 rounded-md border border-app-border px-2.5 app-text-control-sm text-app-ink transition-colors hover:bg-app-surface-hover disabled:opacity-60"
        >
          {busyAction === 'download' ? (
            <Loader2 size={14} className="animate-spin" />
          ) : (
            <Download size={14} />
          )}
          {t('files.actions.download')}
        </button>
        <button
          type="button"
          onClick={onMove}
          disabled={busyAction !== null}
          className="inline-flex h-8 items-center gap-2 rounded-md border border-app-border px-2.5 app-text-control-sm text-app-ink transition-colors hover:bg-app-surface-hover disabled:opacity-60"
        >
          {busyAction === 'move' ? (
            <Loader2 size={14} className="animate-spin" />
          ) : (
            <FolderInput size={14} />
          )}
          {t('drive.actions.move')}
        </button>
        <button
          type="button"
          onClick={onDelete}
          disabled={busyAction !== null}
          className="inline-flex h-8 items-center gap-2 rounded-md border border-app-danger/30 px-2.5 app-text-control-sm text-app-danger transition-colors hover:bg-app-danger/10 disabled:opacity-60"
        >
          {busyAction === 'delete' ? (
            <Loader2 size={14} className="animate-spin" />
          ) : (
            <Trash2 size={14} />
          )}
          {t('files.actions.delete')}
        </button>
      </div>
    </div>
  );
}

function Breadcrumbs({
  breadcrumbs,
  onSelect,
  rootLabel,
}: {
  breadcrumbs: FileFolderItem[];
  onSelect: (folderId: string | null) => void;
  rootLabel: string;
}) {
  return (
    <nav className="mt-2 flex min-w-0 flex-wrap items-center gap-1 app-text-caption text-app-ink/55">
      <button
        type="button"
        onClick={() => onSelect(null)}
        className="inline-flex items-center gap-1 rounded-md px-1.5 py-1 transition-colors hover:bg-app-surface-hover hover:text-app-ink"
      >
        <Home size={13} />
        <span>{rootLabel}</span>
      </button>
      {breadcrumbs.map((folder) => (
        <span
          key={folder.id}
          className="inline-flex min-w-0 items-center gap-1"
        >
          <span className="text-app-ink/30">/</span>
          <button
            type="button"
            onClick={() => onSelect(folder.id)}
            className="max-w-44 truncate rounded-md px-1.5 py-1 transition-colors hover:bg-app-surface-hover hover:text-app-ink"
          >
            {folder.name}
          </button>
        </span>
      ))}
    </nav>
  );
}

function VisibilityControl({
  label,
  onChange,
  value,
}: {
  label: string;
  onChange: (value: FileVisibility) => void;
  value: FileVisibility;
}) {
  const { t } = useTranslation('apps');
  return (
    <fieldset
      aria-label={label}
      className="flex h-9 items-center gap-1 rounded-md border border-app-border bg-app-surface px-1"
    >
      {(['private', 'workspace'] as const).map((option) => {
        const Icon = option === 'private' ? Lock : Share2;
        return (
          <button
            key={option}
            type="button"
            onClick={() => onChange(option)}
            aria-pressed={value === option}
            title={t(`files.visibility.${option}`)}
            className={cn(
              'inline-flex h-7 items-center gap-1.5 rounded px-2 app-text-control-sm transition-colors',
              value === option
                ? 'bg-app-accent text-app-accent-fg'
                : 'text-app-ink/65 hover:bg-app-surface-hover hover:text-app-ink',
            )}
          >
            <Icon size={14} />
            <span>{t(`files.visibility.${option}`)}</span>
          </button>
        );
      })}
    </fieldset>
  );
}

function VisibilityReadOnlyControl({
  label,
  value,
}: {
  label: string;
  value: FileVisibility;
}) {
  const { t } = useTranslation('apps');
  const Icon = value === 'private' ? Lock : Share2;
  return (
    <fieldset
      aria-label={label}
      className="flex h-9 items-center gap-2 rounded-md border border-app-border bg-app-surface px-3 app-text-control-sm text-app-ink/70"
    >
      <Icon size={14} />
      <span>{label}</span>
      <span className="text-app-ink">{t(`files.visibility.${value}`)}</span>
    </fieldset>
  );
}

function FolderTile({
  busy,
  folder,
  onDelete,
  onEdit,
  onMove,
  onOpen,
  onSelectedChange,
  selected,
}: {
  busy: boolean;
  folder: FileFolderItem;
  onDelete: () => void;
  onEdit: () => void;
  onMove: () => void;
  onOpen: () => void;
  onSelectedChange: (checked: boolean) => void;
  selected: boolean;
}) {
  const { t } = useTranslation('apps');
  const VisibilityIcon = folder.visibility === 'private' ? Lock : Share2;
  return (
    <article
      className={cn(
        'group rounded-md border bg-app-surface p-3 transition-colors hover:border-app-accent/40',
        selected
          ? 'border-app-accent ring-1 ring-app-accent/40'
          : 'border-app-border',
      )}
    >
      <div className="flex items-start justify-between gap-2">
        <button
          type="button"
          onClick={onOpen}
          className="flex min-w-0 flex-1 flex-col items-start gap-3 text-left"
        >
          <span className="flex size-11 items-center justify-center rounded-md bg-app-accent/12 text-app-accent">
            <Folder size={23} />
          </span>
          <span className="app-text-body-sm line-clamp-2 min-h-10 w-full break-words font-semibold text-app-ink">
            {folder.name}
          </span>
        </button>
        <input
          type="checkbox"
          checked={selected}
          onChange={(event) => onSelectedChange(event.currentTarget.checked)}
          aria-label={t('files.selection.selectFolder', { name: folder.name })}
          className="size-4 shrink-0 rounded border-app-border accent-app-accent"
        />
      </div>
      <div className="mt-3 flex items-center justify-between gap-2">
        <span className="inline-flex min-w-0 items-center gap-1 app-text-caption text-app-ink/55">
          <VisibilityIcon size={12} />
          <span className="truncate">
            {t(`files.visibility.${folder.visibility}`)}
          </span>
        </span>
        {folder.can_manage ? (
          <span className="flex shrink-0 items-center gap-1">
            <button
              type="button"
              onClick={onEdit}
              title={t('files.actions.editFolder')}
              aria-label={t('files.actions.editFolder')}
              className="flex size-7 items-center justify-center rounded-md text-app-ink/55 transition-colors hover:bg-app-surface-hover hover:text-app-ink"
            >
              <Pencil size={14} />
            </button>
            <button
              type="button"
              onClick={onMove}
              title={t('drive.actions.move')}
              aria-label={t('drive.actions.move')}
              className="flex size-7 items-center justify-center rounded-md text-app-ink/55 transition-colors hover:bg-app-surface-hover hover:text-app-ink"
            >
              <FolderInput size={14} />
            </button>
            <button
              type="button"
              onClick={onDelete}
              disabled={busy}
              title={t('files.actions.deleteFolder')}
              aria-label={t('files.actions.deleteFolder')}
              className="flex size-7 items-center justify-center rounded-md text-app-ink/55 transition-colors hover:bg-app-danger/10 hover:text-app-danger disabled:opacity-60"
            >
              {busy ? (
                <Loader2 size={14} className="animate-spin" />
              ) : (
                <Trash2 size={14} />
              )}
            </button>
          </span>
        ) : null}
      </div>
    </article>
  );
}

function FileTile({
  busy,
  canPreview,
  file,
  formatDate,
  onDelete,
  onDownload,
  onMove,
  onPreview,
  onRename,
  onSelectedChange,
  onVersions,
  previewing,
  selected,
  t,
}: {
  busy: boolean;
  canPreview: boolean;
  file: FileItem;
  formatDate: (value: string) => string;
  onDelete: () => void;
  onDownload: () => void;
  onMove: () => void;
  onPreview: () => void;
  onRename: () => void;
  onSelectedChange: (checked: boolean) => void;
  onVersions: () => void;
  previewing: boolean;
  selected: boolean;
  t: (key: string, options?: Record<string, unknown>) => string;
}) {
  const VisibilityIcon = file.visibility === 'private' ? Lock : Share2;
  return (
    <article
      className={cn(
        'rounded-md border bg-app-surface p-3 transition-colors hover:border-app-accent/40',
        selected
          ? 'border-app-accent ring-1 ring-app-accent/40'
          : 'border-app-border',
      )}
    >
      <div className="flex items-start justify-between gap-2">
        <div className="flex min-w-0 flex-1 flex-col items-start gap-3">
          <span className="flex size-11 items-center justify-center rounded-md bg-app-surface-hover text-app-ink/65">
            <File size={22} />
          </span>
          <span className="app-text-body-sm line-clamp-2 min-h-10 w-full break-words font-semibold text-app-ink">
            {file.filename}
          </span>
        </div>
        <input
          type="checkbox"
          checked={selected}
          onChange={(event) => onSelectedChange(event.currentTarget.checked)}
          aria-label={t('files.selection.selectFile', { name: file.filename })}
          className="size-4 shrink-0 rounded border-app-border accent-app-accent"
        />
      </div>
      <div className="mt-2 space-y-1 app-text-caption text-app-ink/55">
        <div>{formatFileSize(file.size_bytes)}</div>
        <div>{formatDate(file.updated_at)}</div>
        <div className="flex items-center gap-1">
          <VisibilityIcon size={12} />
          <span>{t(`files.visibility.${file.visibility}`)}</span>
        </div>
        {file.version_count > 1 ? (
          <div>{t('drive.versions.version', { number: file.version_number })}</div>
        ) : null}
      </div>
      <div className="mt-3 flex flex-wrap items-center justify-end gap-1">
        {file.can_delete ? (
          <>
            <button
              type="button"
              onClick={onRename}
              disabled={busy}
              title={t('drive.actions.rename')}
              aria-label={t('drive.actions.rename')}
              className="flex size-8 items-center justify-center rounded-md text-app-ink/60 transition-colors hover:bg-app-surface-hover hover:text-app-ink disabled:opacity-60"
            >
              <Pencil size={15} />
            </button>
            <button
              type="button"
              onClick={onMove}
              disabled={busy}
              title={t('drive.actions.move')}
              aria-label={t('drive.actions.move')}
              className="flex size-8 items-center justify-center rounded-md text-app-ink/60 transition-colors hover:bg-app-surface-hover hover:text-app-ink disabled:opacity-60"
            >
              <FolderInput size={15} />
            </button>
          </>
        ) : null}
        <button
          type="button"
          onClick={onVersions}
          disabled={busy}
          title={t('drive.actions.versions')}
          aria-label={t('drive.actions.versions')}
          className="flex size-8 items-center justify-center rounded-md text-app-ink/60 transition-colors hover:bg-app-surface-hover hover:text-app-ink disabled:opacity-60"
        >
          <History size={15} />
        </button>
        {canPreview ? (
          <button
            type="button"
            onClick={onPreview}
            disabled={busy || previewing}
            title={t('files.actions.preview')}
            aria-label={t('files.actions.preview')}
            className="flex size-8 items-center justify-center rounded-md text-app-ink/60 transition-colors hover:bg-app-surface-hover hover:text-app-ink disabled:opacity-60"
          >
            {previewing ? (
              <Loader2 size={15} className="animate-spin" />
            ) : (
              <Eye size={15} />
            )}
          </button>
        ) : null}
        <button
          type="button"
          onClick={onDownload}
          disabled={busy}
          title={t('files.actions.download')}
          aria-label={t('files.actions.download')}
          className="flex size-8 items-center justify-center rounded-md text-app-ink/60 transition-colors hover:bg-app-surface-hover hover:text-app-ink disabled:opacity-60"
        >
          {busy ? (
            <Loader2 size={15} className="animate-spin" />
          ) : (
            <Download size={15} />
          )}
        </button>
        {file.can_delete ? (
          <button
            type="button"
            onClick={onDelete}
            disabled={busy}
            title={t('files.actions.delete')}
            aria-label={t('files.actions.delete')}
            className="flex size-8 items-center justify-center rounded-md text-app-ink/60 transition-colors hover:bg-app-danger/10 hover:text-app-danger disabled:opacity-60"
          >
            <Trash2 size={15} />
          </button>
        ) : null}
      </div>
    </article>
  );
}

function FolderDialog({
  error,
  folderName,
  folderVisibility,
  mode,
  onClose,
  onNameChange,
  onSubmit,
  onVisibilityChange,
  saving,
  visibilityMode,
}: {
  error: string | null;
  folderName: string;
  folderVisibility: FileVisibility;
  mode: 'create' | 'edit';
  onClose: () => void;
  onNameChange: (value: string) => void;
  onSubmit: () => void;
  onVisibilityChange: (value: FileVisibility) => void;
  saving: boolean;
  visibilityMode: 'editable' | 'inherited' | 'locked';
}) {
  const { t } = useTranslation(['apps', 'common']);
  const readOnlyVisibilityLabel =
    visibilityMode === 'inherited'
      ? t('files.fields.inheritedVisibility')
      : t('files.fields.visibilityLocked');
  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/35 p-4">
      <dialog
        open
        className="w-full max-w-md rounded-md border border-app-border bg-app-surface p-4 shadow-2xl"
        aria-labelledby="file-folder-dialog-title"
      >
        <div className="flex items-center justify-between gap-3">
          <h2
            id="file-folder-dialog-title"
            className="app-text-title text-app-ink"
          >
            {mode === 'create'
              ? t('files.dialog.createTitle')
              : t('files.dialog.editTitle')}
          </h2>
          <button
            type="button"
            onClick={onClose}
            title={t('common:actions.close')}
            aria-label={t('common:actions.close')}
            className="flex size-8 items-center justify-center rounded-md text-app-ink/55 transition-colors hover:bg-app-surface-hover hover:text-app-ink"
          >
            <X size={16} />
          </button>
        </div>

        <label className="app-text-control-sm mt-4 block text-app-ink">
          <span>{t('files.fields.folderName')}</span>
          <input
            value={folderName}
            onChange={(event) => onNameChange(event.currentTarget.value)}
            className="app-text-body-sm mt-1 w-full rounded-md border border-app-border bg-app-bg px-3 py-2 text-app-ink outline-none transition-colors focus:border-app-accent"
            placeholder={t('files.fields.folderNamePlaceholder')}
          />
        </label>

        <div className="mt-4">
          {visibilityMode === 'editable' ? (
            <VisibilityControl
              label={t('files.fields.visibility')}
              onChange={onVisibilityChange}
              value={folderVisibility}
            />
          ) : (
            <VisibilityReadOnlyControl
              label={readOnlyVisibilityLabel}
              value={folderVisibility}
            />
          )}
        </div>

        <FormMessage
          className="mt-4"
          id="file-folder-form-error"
          message={error}
          tone="error"
          variant="form"
        />

        <div className="mt-5 flex justify-end gap-2">
          <button
            type="button"
            onClick={onClose}
            className="inline-flex h-9 items-center rounded-md border border-app-border px-3 app-text-control text-app-ink transition-colors hover:bg-app-surface-hover"
          >
            {t('common:actions.cancel')}
          </button>
          <button
            type="button"
            onClick={onSubmit}
            disabled={saving || !folderName.trim()}
            className="inline-flex h-9 items-center gap-2 rounded-md bg-app-accent px-3 app-text-control text-app-accent-fg transition-opacity disabled:opacity-60"
          >
            {saving ? <Loader2 size={16} className="animate-spin" /> : null}
            {mode === 'create'
              ? t('common:actions.create')
              : t('common:actions.save')}
          </button>
        </div>
      </dialog>
    </div>
  );
}
