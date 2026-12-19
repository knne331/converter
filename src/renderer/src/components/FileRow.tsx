import {
  ArrowRight,
  Captions,
  CircleCheck,
  CircleExclamationPoint,
  Download,
  FileCode,
  FileImage,
  FileMusic,
  FileSpreadsheet,
  FileText,
  FileVideo,
  FolderOpen,
  LoaderCircle,
  Trash,
} from 'lucide-react';
import { AUDIO_OUTPUTS, canHaveTransparency, formatLabel, outputOptionsFor } from '../../../shared/formats';
import { baseNameOfPath, formatBytes, totalOutputSize } from '../format';
import type { WorkFile } from '../types';

interface FileRowProps {
  file: WorkFile;
  disabled: boolean;
  onTargetChange: (id: string, target: string) => void;
  onRemove: (id: string) => void;
  onSave: (file: WorkFile) => void;
  onOpenFolder: (folder: string) => void;
}

function FileTile({ file }: { file: WorkFile }) {
  if (file.thumbnail) {
    return (
      <div className={`file-tile file-tile-${file.category} has-thumb`}>
        <img src={file.thumbnail} alt="" draggable={false} />
      </div>
    );
  }

  let icon = <FileImage size={21} strokeWidth={1.9} />;
  if (file.category === 'visual') {
    icon = file.format === 'pdf' ? <FileText size={21} strokeWidth={1.9} /> : <FileImage size={21} strokeWidth={1.9} />;
  } else if (file.category === 'audio') {
    icon = <FileMusic size={21} strokeWidth={1.9} />;
  } else if (file.category === 'video') {
    icon = <FileVideo size={21} strokeWidth={1.9} />;
  } else if (file.category === 'text') {
    icon = <FileText size={21} strokeWidth={1.9} />;
  } else if (file.category === 'subtitle') {
    icon = <Captions size={21} strokeWidth={1.9} />;
  } else if (['csv', 'tsv', 'xlsx'].includes(file.format)) {
    icon = <FileSpreadsheet size={21} strokeWidth={1.9} />;
  } else if (['json', 'jsonl', 'xml', 'toml', 'ini'].includes(file.format)) {
    icon = <FileCode size={21} strokeWidth={1.9} />;
  } else {
    icon = <FileText size={21} strokeWidth={1.9} />;
  }

  return (
    <div className={`file-tile file-tile-${file.category}`} aria-hidden="true">
      {icon}
    </div>
  );
}

const AUDIO_TARGETS = new Set<string>(AUDIO_OUTPUTS);

export function FileRow({ file, disabled, onTargetChange, onRemove, onSave, onOpenFolder }: FileRowProps) {
  const options = outputOptionsFor(file.category, file.format);
  const audioOptions = file.category === 'video' ? options.filter((option) => AUDIO_TARGETS.has(option)) : [];
  const videoOptions = file.category === 'video' ? options.filter((option) => !AUDIO_TARGETS.has(option)) : [];
  const isWorking = file.status === 'working';
  const isDone = file.status === 'done' && Boolean(file.outputs?.length);
  const isError = file.status === 'error';
  const savedFolder = isDone ? file.savedFolder : undefined;
  const savedCount = file.savedOutputIndexes?.length ?? 0;
  const partialSaved = isDone && !savedFolder && savedCount > 0;

  const outputSize = totalOutputSize(file.outputs);
  const sizeText = isDone ? formatBytes(outputSize) : formatBytes(file.size);
  const showTransparencyNote =
    file.category === 'visual' &&
    file.target === 'jpg' &&
    canHaveTransparency(file.format) &&
    !isDone;
  const progress = Math.min(100, Math.max(0, file.progress));
  const manyOutputs = (file.outputs?.length ?? 0) > 1;

  return (
    <article className={`file-row is-${file.status}`} aria-label={file.name}>
      <FileTile file={file} />

      <div className="file-main">
        <div className="file-name" title={file.path}>
          {file.name}
        </div>
        <div className="file-meta">
          <span className="meta-item meta-format">{formatLabel(file.format)}</span>
          {isDone && file.meta && <span className="meta-item">{file.meta}</span>}
          {isDone && savedFolder && (
            <span className="meta-item meta-saved" title={savedFolder}>
              In „{baseNameOfPath(savedFolder)}“ gespeichert
            </span>
          )}
          {partialSaved && (
            <span className="meta-item meta-saved">
              {savedCount} von {file.outputs?.length} gespeichert
            </span>
          )}
          <span className="meta-item" title={isDone ? 'Größe des Ergebnisses' : 'Größe der Ausgangsdatei'}>
            {sizeText}
          </span>
          {showTransparencyNote && (
            <span className="meta-note">Transparenz wird bei JPG weiß</span>
          )}
        </div>

        {isWorking && (
          <div className="file-progress">
            <div
              className="file-progress-track"
              role="progressbar"
              aria-valuemin={0}
              aria-valuemax={100}
              aria-valuenow={progress}
              aria-label={`Fortschritt für ${file.name}`}
            >
              <div className="file-progress-fill" style={{ width: `${progress}%` }} />
            </div>
            <div className="file-progress-info">
              <span>{file.progressLabel ?? 'Wird umgewandelt…'}</span>
              <span>{progress} %</span>
            </div>
          </div>
        )}

        {isError && (
          <p className="file-error" role="alert">
            {file.error ?? 'Die Datei konnte nicht umgewandelt werden.'}
          </p>
        )}
      </div>

      <div className="target-control">
        <ArrowRight size={16} strokeWidth={2.2} className="target-arrow" aria-hidden="true" />
        <label className="sr-only" htmlFor={`target-${file.id}`}>
          Zielformat für {file.name}
        </label>
        <select
          id={`target-${file.id}`}
          className="target-select"
          value={file.target}
          disabled={disabled || isWorking}
          title="Zielformat wählen"
          onChange={(event) => onTargetChange(file.id, event.target.value)}
        >
          {file.category === 'video' ? (
            <>
              <optgroup label="Video">
                {videoOptions.map((option) => (
                  <option key={option} value={option}>
                    {formatLabel(option)}
                  </option>
                ))}
              </optgroup>
              <optgroup label="Ton extrahieren">
                {audioOptions.map((option) => (
                  <option key={option} value={option}>
                    {formatLabel(option)}
                  </option>
                ))}
              </optgroup>
            </>
          ) : (
            options.map((option) => (
              <option key={option} value={option}>
                {formatLabel(option)}
              </option>
            ))
          )}
        </select>
      </div>

      <div className="file-actions">
        {file.status === 'queued' && <span className="status-pill status-ready">Bereit</span>}
        {isWorking && (
          <span className="status-pill status-working">
            <LoaderCircle className="spin" size={15} strokeWidth={2.4} aria-hidden="true" />
            Läuft
          </span>
        )}
        {isDone && (
          <span className="status-pill status-done" title={savedFolder ? `Gespeichert in ${savedFolder}` : undefined}>
            <CircleCheck size={15} strokeWidth={2.5} aria-hidden="true" />
            {savedFolder ? 'Gespeichert' : 'Fertig'}
          </span>
        )}
        {isError && (
          <span className="status-pill status-error">
            <CircleExclamationPoint size={15} strokeWidth={2.4} aria-hidden="true" />
            Fehler
          </span>
        )}

        {isDone && savedFolder && (
          <button
            type="button"
            className="btn-row-save btn-row-saved"
            disabled={disabled}
            title={`Gespeichert in ${savedFolder} – Ordner öffnen`}
            onClick={() => onOpenFolder(savedFolder)}
          >
            <FolderOpen size={15} strokeWidth={2.2} aria-hidden="true" />
            Ordner öffnen
          </button>
        )}

        {isDone && !savedFolder && (
          <button
            type="button"
            className="btn-row-save"
            disabled={disabled}
            title={
              partialSaved
                ? 'Fehlende Seiten speichern'
                : manyOutputs
                  ? `${file.outputs?.length} Seiten in einen Ordner speichern`
                  : 'Datei speichern'
            }
            onClick={() => onSave(file)}
          >
            <Download size={15} strokeWidth={2.2} aria-hidden="true" />
            Speichern
          </button>
        )}

        <button
          type="button"
          className="icon-btn row-remove"
          disabled={disabled}
          aria-label={`${file.name} entfernen`}
          title="Entfernen"
          onClick={() => onRemove(file.id)}
        >
          <Trash size={16} strokeWidth={2} aria-hidden="true" />
        </button>
      </div>
    </article>
  );
}
