import { ArrowRight, CloudUpload, Plus } from 'lucide-react';
import { SUPPORTED_LABELS } from '../../../shared/formats';
import type { CategoryId } from '../../../shared/types';

interface DropzoneProps {
  category: CategoryId;
  disabled: boolean;
  compact?: boolean;
  onPick: () => void;
}

const EXAMPLES: Record<CategoryId, [string, string]> = {
  visual: ['JPG', 'PNG'],
  audio: ['MP3', 'WAV'],
  video: ['MP4', 'MKV'],
  text: ['DOCX', 'TXT'],
  subtitle: ['SRT', 'VTT'],
  data: ['JSON', 'CSV'],
};

const INPUT_LABELS: Record<CategoryId, string[]> = {
  visual: SUPPORTED_LABELS.visualInputs,
  audio: SUPPORTED_LABELS.audioInputs,
  video: SUPPORTED_LABELS.videoInputs,
  text: SUPPORTED_LABELS.textInputs,
  subtitle: SUPPORTED_LABELS.subtitleInputs,
  data: SUPPORTED_LABELS.dataInputs,
};

export function Dropzone({ category, disabled, compact = false, onPick }: DropzoneProps) {
  if (compact) {
    return (
      <button type="button" className="add-more" onClick={onPick} disabled={disabled}>
        <span className="add-more-icon" aria-hidden="true">
          <Plus size={18} strokeWidth={2.4} />
        </span>
        <span className="add-more-copy">
          <strong>Weitere Dateien hinzufügen</strong>
          <span>Klicken oder Dateien und Ordner hierher ziehen</span>
        </span>
        <span className="add-more-hint" aria-hidden="true">
          {INPUT_LABELS[category].slice(0, 4).join(', ')}
        </span>
      </button>
    );
  }

  const [fromLabel, toLabel] = EXAMPLES[category];
  const formats = INPUT_LABELS[category];

  return (
    <button type="button" className="dropzone" onClick={onPick} disabled={disabled}>
      <span className="dropzone-art" aria-hidden="true">
        <span className="drop-chip">{fromLabel}</span>
        <span className="drop-arrow">
          <ArrowRight size={17} strokeWidth={2.5} />
        </span>
        <span className="drop-chip drop-chip-accent">{toLabel}</span>
      </span>

      <span className="dropzone-title">Dateien hier ablegen</span>
      <span className="dropzone-sub">oder klicken, um Dateien auszuwählen. Ordner kannst du hierher ziehen.</span>

      <span className="dropzone-formats">
        <span className="dropzone-formats-icon" aria-hidden="true">
          <CloudUpload size={14} />
        </span>
        {formats.map((format) => (
          <span key={format} className="format-pill">
            {format}
          </span>
        ))}
      </span>
    </button>
  );
}
