import type { CSSProperties } from 'react';
import { SlidersHorizontal } from 'lucide-react';
import { settingAppliesToFile } from '../../../shared/formats';
import type { CategoryId, ConversionSettings } from '../../../shared/types';
import type { WorkFile } from '../types';

interface SettingsBarProps {
  category: CategoryId;
  files: WorkFile[];
  settings: ConversionSettings;
  disabled: boolean;
  onChange: (patch: Partial<ConversionSettings>) => void;
}

const WIDTH_OPTIONS = [
  { value: 'original', label: 'Original' },
  { value: '3840', label: '3840 px' },
  { value: '2560', label: '2560 px' },
  { value: '1920', label: '1920 px' },
  { value: '1280', label: '1280 px' },
];

export function SettingsBar({ category, files, settings, disabled, onChange }: SettingsBarProps) {
  const showQuality = files.some((file) => settingAppliesToFile(file, 'quality'));
  const showMaxWidth = files.some((file) => settingAppliesToFile(file, 'maxWidth'));
  const showPdfScale = files.some((file) => settingAppliesToFile(file, 'pdfScale'));
  const showPages = files.some((file) => settingAppliesToFile(file, 'pages'));
  const showBitrate = files.some((file) => settingAppliesToFile(file, 'bitrate'));
  const showIndent = files.some((file) => settingAppliesToFile(file, 'indent'));

  if (!showQuality && !showMaxWidth && !showPdfScale && !showPages && !showBitrate && !showIndent) {
    return null;
  }

  const rangeFill = `${Math.min(100, Math.max(0, ((settings.quality - 40) / 60) * 100))}%`;

  return (
    <div className="settings-bar">
      <div className="settings-title">
        <SlidersHorizontal size={15} strokeWidth={2.2} aria-hidden="true" />
        <span>Einstellungen</span>
      </div>

      <div className="settings-controls">
        {showQuality && (
          <div className="setting setting-quality">
            <label className="setting-label" htmlFor="setting-quality">
              Qualität
              <span className="setting-value">{settings.quality} %</span>
            </label>
            <input
              id="setting-quality"
              className="range"
              type="range"
              min={40}
              max={100}
              step={1}
              value={settings.quality}
              disabled={disabled}
              style={{ '--range-fill': rangeFill } as CSSProperties}
              onChange={(event) => onChange({ quality: Number(event.target.value) })}
            />
          </div>
        )}

        {showMaxWidth && (
          <div className="setting setting-inline">
            <label className="setting-label" htmlFor="setting-width" title="Bilder werden nur verkleinert, nie vergrößert.">
              Max. Breite
            </label>
            <select
              id="setting-width"
              className="select-control"
              value={settings.maxWidth === null ? 'original' : String(settings.maxWidth)}
              disabled={disabled}
              onChange={(event) =>
                onChange({
                  maxWidth: event.target.value === 'original' ? null : Number(event.target.value),
                })
              }
            >
              {WIDTH_OPTIONS.map((option) => (
                <option key={option.value} value={option.value}>
                  {option.label}
                </option>
              ))}
            </select>
          </div>
        )}

        {showPdfScale && (
          <div className="setting setting-inline">
            <span className="setting-label" id="pdf-scale-label" title="Mehr bedeutet schärfer und größer.">
              PDF-Auflösung
            </span>
            <div className="segmented" role="group" aria-labelledby="pdf-scale-label">
              {[1, 2, 3, 4].map((scale) => (
                <button
                  key={scale}
                  type="button"
                  className="segment"
                  aria-pressed={settings.pdfScale === scale}
                  disabled={disabled}
                  onClick={() => onChange({ pdfScale: scale })}
                >
                  {scale}×
                </button>
              ))}
            </div>
          </div>
        )}

        {showPages && (
          <div className="setting setting-inline">
            <label
              className="setting-label"
              htmlFor="setting-pages"
              title="Leer lassen für alle Seiten. Einzelne Seiten oder Bereiche mit Komma trennen, z. B. 1-3,5"
            >
              Seiten
            </label>
            <input
              id="setting-pages"
              className="pages-control"
              type="text"
              inputMode="numeric"
              placeholder="Alle"
              autoComplete="off"
              spellCheck={false}
              maxLength={80}
              value={settings.pages}
              disabled={disabled}
              title="Leer lassen für alle Seiten. Einzelne Seiten oder Bereiche mit Komma trennen, z. B. 1-3,5"
              aria-describedby="setting-pages-hint"
              onChange={(event) => onChange({ pages: event.target.value })}
            />
            <span className="setting-unit" id="setting-pages-hint">
              z. B. 1-3,5 · leer = alle
            </span>
          </div>
        )}

        {showBitrate && (
          <div className="setting setting-inline">
            <span className="setting-label" id="bitrate-label">
              Bitrate
            </span>
            <div className="segmented" role="group" aria-labelledby="bitrate-label">
              {[192, 256, 320].map((bitrate) => (
                <button
                  key={bitrate}
                  type="button"
                  className="segment"
                  aria-pressed={settings.bitrate === bitrate}
                  disabled={disabled}
                  onClick={() => onChange({ bitrate })}
                >
                  {bitrate}
                </button>
              ))}
            </div>
            <span className="setting-unit">kbit/s</span>
          </div>
        )}

        {showIndent && (
          <div className="setting setting-inline">
            <span className="setting-label" id="indent-label">
              Einrückung
            </span>
            <div className="segmented" role="group" aria-labelledby="indent-label">
              {[2, 4].map((indent) => (
                <button
                  key={indent}
                  type="button"
                  className="segment"
                  aria-pressed={settings.indent === indent}
                  disabled={disabled}
                  onClick={() => onChange({ indent: indent as 2 | 4 })}
                >
                  {indent}
                </button>
              ))}
            </div>
            <span className="setting-unit">Leerzeichen</span>
          </div>
        )}
      </div>
    </div>
  );
}
