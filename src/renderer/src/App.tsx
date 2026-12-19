import { useCallback, useEffect, useRef, useState } from 'react';
import { getVersion } from '@tauri-apps/api/app';
import {
  ArrowDownUp,
  CircleCheck,
  CloudUpload,
  Download,
  FolderOpen,
  Info,
  LoaderCircle,
  ShieldCheck,
  Trash,
  X,
} from 'lucide-react';
import {
  CATEGORY_BY_ID,
  DEFAULT_SETTINGS,
  defaultTargetFor,
  formatLabel,
  hasImageThumbnail,
  settingAppliesToFile,
} from '../../shared/formats';
import type {
  CategoryId,
  ConversionSettings,
  DescribeResult,
  FileDescriptor,
  OutputFile,
  SaveResult,
} from '../../shared/types';
import { BrandMark } from './components/BrandMark';
import { CategoryTabs } from './components/CategoryTabs';
import { Dropzone } from './components/Dropzone';
import { FileRow } from './components/FileRow';
import { FormatsDialog } from './components/FormatsDialog';
import { SettingsBar } from './components/SettingsBar';
import { ToastRegion } from './components/Toasts';
import { onFileDrop } from './api';
import {
  baseNameOfPath,
  createId,
  dirNameOfPath,
  formatBytes,
  formatNamesList,
  totalOutputSize,
} from './format';
import type { ToastAction, ToastItem, ToastKind, WorkFile } from './types';
import { useConversionQueue } from './useConversionQueue';

const MAX_TOASTS = 3;

type SaveMode = 'ask' | 'source' | 'folder';

const SAVE_MODES: { id: SaveMode; label: string }[] = [
  { id: 'ask', label: 'Jedes Mal fragen' },
  { id: 'source', label: 'Neben der Originaldatei' },
  { id: 'folder', label: 'In festen Ordner' },
];

interface SaveCandidate {
  output: OutputFile;
  fileId: string;
  outputIndex: number;
  outputCount: number;
  savedIndexes: number[];
  sourceFolder: string;
}

interface SaveOutcome {
  result: SaveResult;
  savedCount: number;
  failedCount: number;
  savedFolder?: string;
}

function readStored(key: string): string {
  try {
    return window.localStorage.getItem(key) ?? '';
  } catch {
    return '';
  }
}

function writeStored(key: string, value: string) {
  try {
    if (value) window.localStorage.setItem(key, value);
    else window.localStorage.removeItem(key);
  } catch {
    // Ohne localStorage gilt die Einstellung nur für diese Sitzung.
  }
}

function readSaveMode(): SaveMode {
  const stored = readStored('converter.saveMode');
  return stored === 'source' || stored === 'folder' ? stored : 'ask';
}

function settingAffectsFile(file: WorkFile, patch: Partial<ConversionSettings>): boolean {
  return (Object.keys(patch) as (keyof ConversionSettings)[]).some((key) =>
    settingAppliesToFile(file, key),
  );
}

function pendingOutputCount(file: WorkFile): number {
  const saved = new Set(file.savedOutputIndexes ?? []);
  return (file.outputs ?? []).filter((_, index) => !saved.has(index)).length;
}

function buildSaveCandidates(
  file: WorkFile,
  outputs: OutputFile[],
  savedIndexes: number[] = [],
): SaveCandidate[] {
  const saved = new Set(savedIndexes);
  return outputs
    .map((output, outputIndex) => ({
      output,
      fileId: file.id,
      outputIndex,
      outputCount: outputs.length,
      savedIndexes,
      sourceFolder: dirNameOfPath(file.path),
    }))
    .filter((candidate) => !saved.has(candidate.outputIndex));
}

function pendingSaveCandidates(file: WorkFile): SaveCandidate[] {
  return buildSaveCandidates(file, file.outputs ?? [], file.savedOutputIndexes ?? []);
}

export default function App() {
  const [category, setCategory] = useState<CategoryId>('visual');
  const {
    files,
    addFiles,
    removeFile,
    clearCategory,
    patchFile,
    beginFile,
    finishFile,
    failFile,
    changeTarget,
    resetWhere,
    requeueFile,
    updateProgress,
  } = useConversionQueue();
  const [settings, setSettings] = useState<ConversionSettings>(DEFAULT_SETTINGS);
  const [saveMode, setSaveMode] = useState<SaveMode>(readSaveMode);
  const [saveFolder, setSaveFolder] = useState<string>(() => readStored('converter.saveFolder'));
  const [lastSaveDir, setLastSaveDir] = useState<string>(() => readStored('converter.lastSaveDir'));
  const [isConverting, setIsConverting] = useState(false);
  const [isSaving, setIsSaving] = useState(false);
  const [isCancelling, setIsCancelling] = useState(false);
  const [dragging, setDragging] = useState(false);
  const [formatsOpen, setFormatsOpen] = useState(false);
  const [toasts, setToasts] = useState<ToastItem[]>([]);
  const [appVersion, setAppVersion] = useState(__APP_VERSION__);

  useEffect(() => {
    // Die im Build eingebettete Version bleibt sichtbar, falls die Abfrage fehlschlägt.
    void getVersion()
      .then(setAppVersion)
      .catch(() => undefined);
  }, []);

  const timers = useRef(new Map<string, number>());
  const cancelRequestedRef = useRef(false);

  useEffect(() => {
    writeStored('converter.saveMode', saveMode === 'ask' ? '' : saveMode);
  }, [saveMode]);

  useEffect(() => {
    writeStored('converter.saveFolder', saveFolder);
  }, [saveFolder]);

  useEffect(() => {
    writeStored('converter.lastSaveDir', lastSaveDir);
  }, [lastSaveDir]);

  const activeFiles = files.filter((file) => file.category === category);
  const pendingFiles = activeFiles.filter(
    (file) => file.status === 'queued' || file.status === 'error',
  );
  const doneFiles = activeFiles.filter(
    (file) => file.status === 'done' && (file.outputs?.length ?? 0) > 0,
  );
  const busy = isConverting || isSaving;
  const busyRef = useRef(busy);
  busyRef.current = busy;
  const addFromPathsRef = useRef<(paths: string[]) => Promise<void>>(async () => undefined);

  const counts: Record<CategoryId, number> = { visual: 0, audio: 0, video: 0, text: 0, subtitle: 0, data: 0 };
  for (const file of files) counts[file.category] += 1;

  const unsavedDoneFiles = doneFiles.filter(
    (file) => !file.savedFolder && pendingOutputCount(file) > 0,
  );
  const totalUnsavedOutputs = unsavedDoneFiles.reduce(
    (sum, file) => sum + pendingOutputCount(file),
    0,
  );
  const savedFolders = Array.from(
    new Set(
      doneFiles
        .map((file) => file.savedFolder)
        .filter((folder): folder is string => Boolean(folder)),
    ),
  );
  const allSaved =
    !isConverting &&
    doneFiles.length > 0 &&
    pendingFiles.length === 0 &&
    totalUnsavedOutputs === 0;
  const hasQueuedActive = activeFiles.some((file) => file.status === 'queued');
  const onlyErrors = !hasQueuedActive && pendingFiles.length > 0;
  const doneCount = activeFiles.filter((file) => file.status === 'done').length;
  const allDone =
    activeFiles.length > 0 &&
    pendingFiles.length === 0 &&
    doneFiles.length === activeFiles.length;
  const totalInputSize = activeFiles.reduce((sum, file) => sum + file.size, 0);
  const totalResultSize = doneFiles.reduce(
    (sum, file) => sum + totalOutputSize(file.outputs),
    0,
  );

  let convertLabel = '';
  if (isConverting) convertLabel = 'Wird umgewandelt…';
  else if (onlyErrors) convertLabel = 'Erneut versuchen';
  else if (pendingFiles.length === 1) convertLabel = `In ${formatLabel(pendingFiles[0].target)} umwandeln`;
  else if (pendingFiles.length > 1) convertLabel = `${pendingFiles.length} Dateien umwandeln`;

  const saveAllLabel = isSaving
    ? 'Wird gespeichert…'
    : totalUnsavedOutputs === 1
      ? 'Datei speichern'
      : 'Alle speichern';

  const dismissToast = useCallback((id: string) => {
    const timer = timers.current.get(id);
    if (timer !== undefined) {
      window.clearTimeout(timer);
      timers.current.delete(id);
    }
    setToasts((previous) => previous.filter((toast) => toast.id !== id));
  }, []);

  const pushToast = useCallback(
    (kind: ToastKind, message: string, action?: ToastAction) => {
      const id = createId();
      setToasts((previous) => [...previous.slice(-(MAX_TOASTS - 1)), { id, kind, message, action }]);
      const timeout = window.setTimeout(
        () => {
          timers.current.delete(id);
          setToasts((previous) => previous.filter((toast) => toast.id !== id));
        },
        action ? 9000 : kind === 'error' ? 8000 : 5200,
      );
      timers.current.set(id, timeout);
    },
    [],
  );

  useEffect(() => {
    const currentTimers = timers.current;
    return () => {
      for (const timer of currentTimers.values()) window.clearTimeout(timer);
    };
  }, []);

  useEffect(
    () =>
      window.api.onConvertProgress((event) =>
        updateProgress(event.id, event.progress, event.label),
      ),
    [updateProgress],
  );

  function loadThumbnail(id: string, filePath: string) {
    void window.api
      .getThumbnail(filePath)
      .then((thumbnail) => {
        if (thumbnail) patchFile(id, { thumbnail });
      })
      .catch(() => undefined);
  }

  function ingestResult(described: DescribeResult) {
    const incoming = described.files;
    if (incoming.length === 0) {
      pushToast(
        'info',
        described.foldersScanned > 0
          ? 'In diesem Ordner wurden keine unterstützten Dateien gefunden.'
          : 'Keine unterstützten Dateien gefunden.',
      );
      return;
    }

    const currentCategory = category;
    const existingKeys = new Set(files.map((file) => file.path.toLowerCase()));
    const unique = incoming.filter((file) => !existingKeys.has(file.path.toLowerCase()));
    const duplicateCount = incoming.length - unique.length;

    const supported = unique.filter(
      (file): file is FileDescriptor & { category: CategoryId } => file.category !== null,
    );
    const unsupported = unique.filter((file) => file.category === null);

    let destination: CategoryId | null = null;
    if (supported.length > 0) {
      destination = supported.some((file) => file.category === currentCategory)
        ? currentCategory
        : supported[0].category;
    }

    const accepted = destination
      ? supported.filter((file) => file.category === destination)
      : [];
    const otherCount = supported.length - accepted.length;

    if (accepted.length > 0 && destination) {
      const additions: WorkFile[] = accepted.map((file) => ({
        id: createId(),
        path: file.path,
        name: file.name,
        size: file.size,
        format: file.ext,
        category: file.category,
        target: defaultTargetFor(file.category, file.ext),
        status: 'queued',
        progress: 0,
      }));

      if (destination !== currentCategory) setCategory(destination);
      addFiles(additions);

      for (const addition of additions) {
        if (addition.category === 'visual' && hasImageThumbnail(addition.format)) {
          loadThumbnail(addition.id, addition.path);
        }
      }
    }

    if (unsupported.length > 0) {
      pushToast('info', `Nicht unterstützt: ${formatNamesList(unsupported.map((file) => file.name))}`);
    }
    if (duplicateCount > 0) {
      pushToast(
        'info',
        duplicateCount === 1
          ? 'Eine Datei ist bereits in der Liste.'
          : `${duplicateCount} Dateien sind bereits in der Liste.`,
      );
    }
    if (otherCount > 0 && destination) {
      const destinationLabel = CATEGORY_BY_ID[destination].label;
      pushToast(
        'info',
        `${otherCount} ${otherCount === 1 ? 'Datei passt' : 'Dateien passen'} nicht zu „${destinationLabel}“ und ${otherCount === 1 ? 'wurde' : 'wurden'} nicht hinzugefügt.`,
      );
    }
    if (described.truncated) {
      pushToast('info', 'Aus dem Ordner wurden nur die ersten 200 Dateien übernommen.');
    }
  }

  async function addFromPaths(paths: string[]) {
    if (paths.length === 0) {
      pushToast('info', 'Keine Dateien gefunden.');
      return;
    }
    try {
      const described = await window.api.describePaths(paths);
      ingestResult(described);
    } catch (error) {
      console.error(error);
      pushToast('error', 'Die Dateien konnten nicht gelesen werden.');
    }
  }

  addFromPathsRef.current = addFromPaths;

  useEffect(() => {
    let dispose: (() => void) | undefined;
    let cancelled = false;

    void onFileDrop({
      onEnter: () => {
        if (!busyRef.current) setDragging(true);
      },
      onLeave: () => setDragging(false),
      onDrop: (paths) => {
        setDragging(false);
        if (busyRef.current) {
          pushToast('info', 'Warte, bis der aktuelle Vorgang abgeschlossen ist.');
          return;
        }
        if (paths.length === 0) {
          pushToast('info', 'Die abgelegten Elemente konnten nicht gelesen werden.');
          return;
        }
        void addFromPathsRef.current(paths);
      },
    })
      .then((stop) => {
        if (cancelled) stop();
        else dispose = stop;
      })
      .catch(() => undefined);

    return () => {
      cancelled = true;
      dispose?.();
    };
  }, [pushToast]);

  async function handlePick() {
    if (busy) return;
    try {
      const described = await window.api.selectFiles(category);
      if (described.files.length > 0) ingestResult(described);
    } catch (error) {
      console.error(error);
      pushToast('error', 'Der Dateidialog konnte nicht geöffnet werden.');
    }
  }

  function handleCategoryChange(next: CategoryId) {
    if (busy) return;
    setCategory(next);
  }

  function handleSettingChange(patch: Partial<ConversionSettings>) {
    if (busy) return;
    setSettings((previous) => ({ ...previous, ...patch }));
    resetWhere(
      (file) =>
        file.category === category &&
        (file.status === 'done' || file.status === 'error') &&
        settingAffectsFile(file, patch),
    );
  }

  function handleTargetChange(id: string, target: string) {
    if (busy) return;
    changeTarget(id, target);
  }

  function handleRemove(id: string) {
    if (busy) return;
    removeFile(id);
  }

  function handleClear() {
    if (busy) return;
    clearCategory(category);
  }

  async function handleConvert() {
    const queue = activeFiles.filter(
      (file) => file.status === 'queued' || file.status === 'error',
    );
    if (queue.length === 0 || busy) return;

    cancelRequestedRef.current = false;
    setIsCancelling(false);
    setIsConverting(true);
    let successCount = 0;
    let failCount = 0;
    let cancelled = false;
    let autoSavedCount = 0;
    let autoFailedCount = 0;
    const autoFolders = new Set<string>();

    try {
      for (const item of queue) {
        if (cancelRequestedRef.current) {
          cancelled = true;
          break;
        }
        beginFile(item.id);

        let result;
        try {
          result = await window.api.convertFile({
            id: item.id,
            path: item.path,
            name: item.name,
            category: item.category,
            inputFormat: item.format,
            targetFormat: item.target,
            settings,
          });
        } catch (error) {
          console.error('Conversion request failed:', error);
          result = {
            id: item.id,
            ok: false,
            error: 'Bei der Umwandlung ist ein unerwarteter Fehler aufgetreten.',
          };
        }

        if (result.ok && result.outputs && result.outputs.length > 0) {
          successCount += 1;
          finishFile(item.id, result.outputs, result.meta);
          const targetFolder =
            saveMode === 'source'
              ? dirNameOfPath(item.path)
              : saveMode === 'folder'
                ? saveFolder
                : '';
          if (targetFolder) {
            try {
              const outcome = await saveCandidates(buildSaveCandidates(item, result.outputs));
              if (outcome) {
                autoSavedCount += outcome.savedCount;
                autoFailedCount += outcome.failedCount;
                if (outcome.savedFolder) autoFolders.add(outcome.savedFolder);
              } else {
                autoFailedCount += result.outputs.length;
              }
            } catch (error) {
              console.error('Auto-save failed:', error);
              autoFailedCount += result.outputs.length;
            }
          }
        } else if (
          result.error === 'Umwandlung abgebrochen.' ||
          cancelRequestedRef.current
        ) {
          requeueFile(item.id);
          cancelled = true;
          break;
        } else {
          failCount += 1;
          const errorMessage =
            result.error ?? 'Die Datei konnte nicht umgewandelt werden.';
          failFile(item.id, errorMessage);
        }
        if (cancelRequestedRef.current) {
          cancelled = true;
          break;
        }
      }
    } finally {
      setIsConverting(false);
      setIsCancelling(false);
      cancelRequestedRef.current = false;
    }

    if (cancelled) {
      pushToast(
        'info',
        successCount > 0
          ? `Umwandlung abgebrochen. ${successCount} ${successCount === 1 ? 'Datei wurde' : 'Dateien wurden'} noch fertig.`
          : 'Umwandlung abgebrochen.',
      );
    } else if (failCount > 0) {
      if (successCount === 0) {
        pushToast(
          'error',
          failCount === 1
            ? 'Die Datei konnte nicht umgewandelt werden.'
            : 'Die Dateien konnten nicht umgewandelt werden.',
        );
      } else {
        pushToast(
          'error',
          `${successCount} von ${successCount + failCount} Dateien wurden umgewandelt. ${failCount} ${failCount === 1 ? 'Datei konnte' : 'Dateien konnten'} nicht umgewandelt werden.`,
        );
      }
    }

    if (autoFailedCount > 0) {
      pushToast(
        'error',
        autoSavedCount > 0
          ? `${autoSavedCount} ${autoSavedCount === 1 ? 'Datei wurde' : 'Dateien wurden'} automatisch gespeichert. ${autoFailedCount} ${autoFailedCount === 1 ? 'Datei konnte' : 'Dateien konnten'} nicht gespeichert werden.`
          : 'Automatisches Speichern fehlgeschlagen. Prüfe den Speicherort.',
      );
    } else if (autoSavedCount > 0) {
      const folderList = [...autoFolders];
      if (folderList.length === 1) {
        const folder = folderList[0];
        pushToast(
          'success',
          `${autoSavedCount} ${autoSavedCount === 1 ? 'Datei' : 'Dateien'} automatisch in „${baseNameOfPath(folder)}“ gespeichert.`,
          folderToastAction(folder),
        );
      } else {
        pushToast(
          'success',
          `${autoSavedCount} ${autoSavedCount === 1 ? 'Datei' : 'Dateien'} automatisch gespeichert.`,
        );
      }
    }
  }

  async function chooseSaveFolder() {
    if (busy) return;
    try {
      const folder = await window.api.chooseFolder(lastSaveDir || saveFolder || undefined);
      if (folder) setSaveFolder(folder);
    } catch (error) {
      console.error(error);
      pushToast('error', 'Der Ordner konnte nicht gewählt werden.');
    }
  }

  async function handleSaveModeChange(next: SaveMode) {
    if (busy || next === saveMode) return;
    if (next === 'folder' && !saveFolder) {
      try {
        const folder = await window.api.chooseFolder(lastSaveDir || undefined);
        if (!folder) return;
        setSaveFolder(folder);
      } catch (error) {
        console.error(error);
        pushToast('error', 'Der Ordner konnte nicht gewählt werden.');
        return;
      }
    }
    setSaveMode(next);
  }

  async function handleCancel() {
    if (!isConverting || isCancelling) return;
    cancelRequestedRef.current = true;
    setIsCancelling(true);
    try {
      await window.api.cancelConversion();
    } catch (error) {
      console.error('Cancel request failed:', error);
      cancelRequestedRef.current = false;
      setIsCancelling(false);
      pushToast('error', 'Das Abbrechen hat nicht geklappt.');
    }
  }

  function folderToastAction(folder: string): ToastAction {
    return {
      label: 'Ordner öffnen',
      onClick: () => openSavedFolder(folder),
    };
  }

  function showSavedToast(result: SaveResult, outputCount: number) {
    if (result.path && (outputCount === 1 || !result.folder)) {
      const savedPath = result.path;
      pushToast('success', `„${baseNameOfPath(savedPath)}“ gespeichert.`, {
        label: 'Im Ordner zeigen',
        onClick: () => {
          void window.api.showInFolder(savedPath).catch(() => undefined);
        },
      });
      return;
    }
    if (!result.folder) return;
    const folder = result.folder;
    const savedCount = result.count ?? outputCount;
    const failedCount = result.failed ?? Math.max(0, outputCount - savedCount);
    const folderName = baseNameOfPath(folder);
    const action = folderToastAction(folder);

    if (failedCount > 0) {
      pushToast(
        'error',
        `${savedCount} von ${savedCount + failedCount} Dateien in „${folderName}“ gespeichert. ${failedCount} ${failedCount === 1 ? 'Datei konnte' : 'Dateien konnten'} nicht gespeichert werden.`,
        action,
      );
    } else {
      pushToast(
        'success',
        `${savedCount} ${savedCount === 1 ? 'Datei' : 'Dateien'} in „${folderName}“ gespeichert.`,
        action,
      );
    }
  }

  async function saveCandidates(candidates: SaveCandidate[]): Promise<SaveOutcome | null> {
    if (candidates.length === 0) return null;
    const outputs = candidates.map((candidate) => candidate.output);
    const sourceFolder = candidates[0].sourceFolder;
    let result: SaveResult;
    if (saveMode === 'source' && sourceFolder) {
      result = await window.api.saveOutputsToFolder(outputs, sourceFolder);
    } else if (saveMode === 'folder' && saveFolder) {
      result = await window.api.saveOutputsToFolder(outputs, saveFolder);
    } else {
      result =
        outputs.length === 1
          ? await window.api.saveOutput(outputs[0], lastSaveDir || undefined)
          : await window.api.saveOutputs(outputs, lastSaveDir || undefined);
    }
    if (!result.saved) return null;
    const savedFolder = result.folder ?? (result.path ? dirNameOfPath(result.path) : undefined);
    const savedPositions = new Set(
      result.savedIndices ?? (result.failed ? [] : candidates.map((_, index) => index)),
    );
    const savedByFile = new Map<string, SaveCandidate[]>();
    candidates.forEach((candidate, position) => {
      if (!savedPositions.has(position)) return;
      const group = savedByFile.get(candidate.fileId) ?? [];
      group.push(candidate);
      savedByFile.set(candidate.fileId, group);
    });
    for (const [fileId, group] of savedByFile) {
      const first = group[0];
      const indexes = new Set(first.savedIndexes);
      for (const candidate of group) indexes.add(candidate.outputIndex);
      if (indexes.size >= first.outputCount && savedFolder) {
        patchFile(fileId, { savedFolder, savedOutputIndexes: undefined });
      } else {
        patchFile(fileId, { savedOutputIndexes: [...indexes].sort((a, b) => a - b) });
      }
    }
    const savedCount = result.count ?? savedPositions.size;
    const failedCount = result.failed ?? Math.max(0, candidates.length - savedCount);
    return { result, savedCount, failedCount, savedFolder };
  }

  async function saveOutputsWithMode(candidates: SaveCandidate[]) {
    if (candidates.length === 0) return;
    setIsSaving(true);
    try {
      const outcome = await saveCandidates(candidates);
      if (!outcome) return;
      if (outcome.savedFolder) setLastSaveDir(outcome.savedFolder);
      showSavedToast(outcome.result, candidates.length);
    } catch (error) {
      console.error('Saving failed:', error);
      pushToast('error', 'Speichern fehlgeschlagen. Prüfe, ob der Zielort beschreibbar ist.');
    } finally {
      setIsSaving(false);
    }
  }

  function handleSaveFile(file: WorkFile) {
    void saveOutputsWithMode(pendingSaveCandidates(file));
  }

  function openSavedFolder(folder: string) {
    void window.api.openFolder(folder).catch(() => {
      pushToast('error', 'Der Ordner konnte nicht geöffnet werden.');
    });
  }

  function handleSaveAll() {
    const candidates = unsavedDoneFiles.flatMap((file) => pendingSaveCandidates(file));
    if (candidates.length === 0) return;
    if (saveMode === 'source') {
      const groups = new Map<string, SaveCandidate[]>();
      for (const candidate of candidates) {
        const group = groups.get(candidate.sourceFolder) ?? [];
        group.push(candidate);
        groups.set(candidate.sourceFolder, group);
      }
      void (async () => {
        for (const group of groups.values()) {
          await saveOutputsWithMode(group);
        }
      })();
      return;
    }
    void saveOutputsWithMode(candidates);
  }

  return (
    <div className="app">
      <div className="app-backdrop" aria-hidden="true" />

      <header className="site-header">
        <div className="shell header-inner">
          <div className="brand">
            <BrandMark size={36} />
            <span className="brand-name">Converter</span>
          </div>
          <div className="header-actions">
            <span className="local-badge">
              <ShieldCheck size={15} strokeWidth={2.2} aria-hidden="true" />
              Bleibt auf deinem PC
            </span>
            <button
              type="button"
              className="btn btn-quiet formats-trigger"
              onClick={() => setFormatsOpen(true)}
              aria-haspopup="dialog"
            >
              <Info size={16} strokeWidth={2.1} aria-hidden="true" />
              Formate
            </button>
          </div>
        </div>
      </header>

      <main className="shell main">
        <section className="hero" aria-labelledby="hero-title">
          <h1 id="hero-title">
            Dateien umwandeln,
            <br />
            ganz ohne Umwege.
          </h1>
          <div className="hero-aside">
            <p>
              Bilder, PDFs, Videos, Audio, Texte und Daten in wenigen Klicks ins richtige
              Format bringen – in hoher Qualität. Deine Dateien bleiben dabei auf diesem PC.
            </p>
          </div>
        </section>

        <CategoryTabs
          active={category}
          counts={counts}
          disabled={busy}
          onChange={handleCategoryChange}
        />

        <section className="workspace" aria-label={CATEGORY_BY_ID[category].label}>
          <div
            id="workspace-panel"
            className={`workspace-card${dragging ? ' is-dragging' : ''}`}
            role="tabpanel"
            aria-labelledby={`tab-${category}`}
          >
            {activeFiles.length === 0 ? (
              <Dropzone category={category} disabled={busy} onPick={() => void handlePick()} />
            ) : (
              <>
                <Dropzone
                  category={category}
                  disabled={busy}
                  compact
                  onPick={() => void handlePick()}
                />

                <SettingsBar
                  category={category}
                  files={activeFiles}
                  settings={settings}
                  disabled={busy}
                  onChange={handleSettingChange}
                />

                <div className="file-list" aria-busy={isConverting}>
                  {activeFiles.map((file) => (
                    <FileRow
                      key={file.id}
                      file={file}
                      disabled={busy}
                      onTargetChange={handleTargetChange}
                      onRemove={handleRemove}
                      onSave={handleSaveFile}
                      onOpenFolder={openSavedFolder}
                    />
                  ))}
                </div>

                {doneFiles.length > 0 && (
                  <section className="save-bar" aria-label="Speicherort für Ergebnisse">
                    <div className="save-bar-head">
                      <span className="save-bar-label">Speichern</span>
                      <div className="save-mode" role="group" aria-label="Speicherart wählen">
                        {SAVE_MODES.map((mode) => (
                          <button
                            key={mode.id}
                            type="button"
                            className={`save-mode-btn${saveMode === mode.id ? ' is-active' : ''}`}
                            aria-pressed={saveMode === mode.id}
                            disabled={busy}
                            onClick={() => void handleSaveModeChange(mode.id)}
                          >
                            {mode.label}
                          </button>
                        ))}
                      </div>
                      {saveMode === 'folder' && (
                        <button
                          type="button"
                          className="save-folder-btn"
                          disabled={busy}
                          title={saveFolder || 'Speicherordner wählen'}
                          onClick={() => void chooseSaveFolder()}
                        >
                          <FolderOpen size={14} strokeWidth={2.1} aria-hidden="true" />
                          <span className="save-folder-name">
                            {saveFolder ? baseNameOfPath(saveFolder) : 'Ordner wählen'}
                          </span>
                          {saveFolder && <span className="save-folder-change">Ändern</span>}
                        </button>
                      )}
                    </div>
                    <p className="save-bar-hint">
                      {saveMode === 'ask' && 'Du wählst den Speicherort nach jeder Umwandlung.'}
                      {saveMode === 'source' && 'Ergebnisse landen automatisch neben der Originaldatei.'}
                      {saveMode === 'folder' &&
                        (saveFolder
                          ? `Ergebnisse landen automatisch in „${baseNameOfPath(saveFolder)}“.`
                          : 'Wähle einen festen Speicherordner.')}
                    </p>
                  </section>
                )}

                <footer className="action-bar">
                  <div className="action-summary" aria-live="polite">
                    {isConverting ? (
                      <>
                        <span className="summary-dot summary-dot-busy" aria-hidden="true" />
                        <span className="summary-main">
                          {doneCount} von {activeFiles.length} fertig
                        </span>
                      </>
                    ) : allDone ? (
                      <>
                        <span className="summary-dot" aria-hidden="true" />
                        <span className="summary-main">
                          {activeFiles.length} {activeFiles.length === 1 ? 'Datei' : 'Dateien'} fertig
                        </span>
                        <span className="summary-size">{formatBytes(totalResultSize)}</span>
                      </>
                    ) : (
                      <>
                        <span className="summary-main">
                          {activeFiles.length} {activeFiles.length === 1 ? 'Datei' : 'Dateien'}
                        </span>
                        <span className="summary-size">{formatBytes(totalInputSize)}</span>
                      </>
                    )}
                  </div>

                  <div className="action-buttons">
                    <button
                      type="button"
                      className="btn btn-ghost"
                      disabled={busy}
                      onClick={handleClear}
                    >
                      <Trash size={15} strokeWidth={2} aria-hidden="true" />
                      Leeren
                    </button>

                    {doneFiles.length > 0 && pendingFiles.length > 0 && totalUnsavedOutputs > 0 && (
                      <button
                        type="button"
                        className="btn btn-secondary"
                        disabled={busy}
                        onClick={handleSaveAll}
                      >
                        <Download size={16} strokeWidth={2.2} aria-hidden="true" />
                        {totalUnsavedOutputs === 1
                          ? 'Ergebnis speichern'
                          : `Fertige speichern (${totalUnsavedOutputs})`}
                      </button>
                    )}

                    {pendingFiles.length > 0 || isConverting ? (
                      <>
                        {isConverting && (
                          <button
                            type="button"
                            className="btn btn-cancel"
                            disabled={isCancelling}
                            onClick={() => void handleCancel()}
                          >
                            {isCancelling ? (
                              <LoaderCircle className="spin" size={16} strokeWidth={2.4} aria-hidden="true" />
                            ) : (
                              <X size={16} strokeWidth={2.4} aria-hidden="true" />
                            )}
                            {isCancelling ? 'Wird abgebrochen…' : 'Abbrechen'}
                          </button>
                        )}
                        <button
                          type="button"
                          className="btn btn-primary"
                          disabled={busy}
                          onClick={() => void handleConvert()}
                        >
                          {isConverting ? (
                            <LoaderCircle className="spin" size={17} strokeWidth={2.4} aria-hidden="true" />
                          ) : (
                            <ArrowDownUp size={17} strokeWidth={2.3} aria-hidden="true" />
                          )}
                          {convertLabel}
                        </button>
                      </>
                    ) : (
                      doneFiles.length > 0 && totalUnsavedOutputs > 0 && (
                        <button
                          type="button"
                          className="btn btn-primary"
                          disabled={busy}
                          onClick={handleSaveAll}
                        >
                          {isSaving ? (
                            <LoaderCircle className="spin" size={17} strokeWidth={2.4} aria-hidden="true" />
                          ) : (
                            <Download size={17} strokeWidth={2.3} aria-hidden="true" />
                          )}
                          {saveAllLabel}
                        </button>
                      )
                    )}
                    {allSaved && savedFolders.length === 1 && (
                        <button
                          type="button"
                          className="btn btn-primary"
                          disabled={busy}
                          onClick={() => openSavedFolder(savedFolders[0])}
                        >
                          <FolderOpen size={17} strokeWidth={2.3} aria-hidden="true" />
                          Ordner öffnen
                        </button>
                      )}
                    {allSaved && savedFolders.length > 1 && (
                        <button type="button" className="btn btn-secondary" disabled>
                          <CircleCheck size={17} strokeWidth={2.3} aria-hidden="true" />
                          Alles gespeichert
                        </button>
                      )}
                  </div>
                </footer>
              </>
            )}
          </div>
        </section>

        <footer className="page-foot">
          <span>{appVersion ? `Converter ${appVersion}` : 'Converter'}</span>
          <span>Lokal auf deinem PC. Ohne Upload. Ohne Anmeldung.</span>
        </footer>
      </main>

      <FormatsDialog open={formatsOpen} onClose={() => setFormatsOpen(false)} />
      <ToastRegion toasts={toasts} onDismiss={dismissToast} />

      {dragging && !busy && (
        <div className="drag-overlay" aria-hidden="true">
          <div className="drag-overlay-card">
            <span className="drag-overlay-icon">
              <CloudUpload size={28} strokeWidth={2} />
            </span>
            <strong>Zum Hinzufügen loslassen</strong>
            <span>Dateien und Ordner werden automatisch erkannt.</span>
          </div>
        </div>
      )}
    </div>
  );
}
