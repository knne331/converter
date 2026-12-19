import { useEffect, useRef, type MouseEvent, type ReactNode } from 'react';
import { AudioLines, Braces, Captions, Clapperboard, FileText, Image as ImageIcon, X } from 'lucide-react';
import { SUPPORTED_LABELS } from '../../../shared/formats';

interface FormatsDialogProps {
  open: boolean;
  onClose: () => void;
}

interface FormatSection {
  id: string;
  title: string;
  tone: 'visual' | 'audio' | 'video' | 'text' | 'subtitle' | 'data';
  icon: ReactNode;
  rows: { label: string; formats: string[] }[];
  note: string;
}

const SECTIONS: FormatSection[] = [
  {
    id: 'visual',
    title: 'Bilder & PDF',
    tone: 'visual',
    icon: <ImageIcon size={19} strokeWidth={2} />,
    rows: [
      { label: 'Rein', formats: SUPPORTED_LABELS.visualInputs },
      { label: 'Bilder werden zu', formats: SUPPORTED_LABELS.imageOutputs },
      { label: 'PDF-Seiten werden zu', formats: SUPPORTED_LABELS.pdfOutputs },
    ],
    note: 'Bilder behalten ihre Größe und werden in höchster Qualität gespeichert (Standard 100 %). WebP wird bei 100 % verlustfrei gespeichert, AVIF ohne Transparenz ebenfalls; TIFF, PNG und PDF sind verlustfrei. Transparenz und 16-Bit-Farbtiefe bleiben erhalten, soweit das Zielformat sie unterstützt. Farbprofile werden in JPG, PNG, WebP und TIFF übernommen; für AVIF und ICO werden Farben nach sRGB umgerechnet. ICO wird als ein Bild bis 256 px mit 8-Bit-RGBA gespeichert. Ein PDF aus einem Bild wird mit 288 dpi angelegt; PDF-Seiten werden ebenso mit 288 dpi in Bilder umgewandelt. Unter „Seiten“ lassen sich einzelne PDF-Seiten oder Bereiche wählen (z. B. 1-3,5); leer heißt alle Seiten. GIF kann auch in Videoformate (MP4, MKV, MOV, WebM, AVI) umgewandelt werden.',
  },
  {
    id: 'audio',
    title: 'Audio',
    tone: 'audio',
    icon: <AudioLines size={19} strokeWidth={2} />,
    rows: [
      { label: 'Rein', formats: SUPPORTED_LABELS.audioInputs },
      { label: 'Wird zu', formats: SUPPORTED_LABELS.audioOutputs },
    ],
    note: 'Audio behält Abtastrate, Kanäle und Bittiefe, soweit das Zielformat sie unterstützt. Passen die Codecs zum Zielformat, wird der Ton ohne Neukodierung übernommen (z. B. FLAC → MKA). Verlustfreie Quellen bleiben auch in M4A (ALAC), Ogg (FLAC), WAV, FLAC und MKA verlustfrei. Verlustbehaftete Ziele werden mit maximaler Bitrate gespeichert (Standard 320 kbit/s). Videos im Video-Bereich können ebenso als Tonspur-Quelle dienen (z. B. MP4 → MP3).',
  },
  {
    id: 'video',
    title: 'Video',
    tone: 'video',
    icon: <Clapperboard size={19} strokeWidth={2} />,
    rows: [
      { label: 'Rein', formats: SUPPORTED_LABELS.videoInputs },
      { label: 'Wird zu', formats: SUPPORTED_LABELS.videoOutputs },
      { label: 'Ton wird zu', formats: SUPPORTED_LABELS.audioOutputs },
    ],
    note: 'Video behält Auflösung, Bildrate und Farbtiefe, soweit das Zielformat sie unterstützt. Passen die Codecs zum Zielformat, wird das Video ohne Neukodierung übernommen (z. B. MP4 → MKV, FLAC/Opus-Ton auch nach MP4). Sonst wird in sehr hoher Qualität neu kodiert (H.264 CRF 15, VP9 CRF 16, Ton mit 320 kbit/s oder mehr). GIF behält Auflösung und Bildrate, hat aber nur 256 Farben. Mit einem Audioziel wird nur die Tonspur extrahiert (z. B. MP4 → MP3); die Bitrate gilt für verlustbehaftete Audioziele. Videos ohne Tonspur melden einen Fehler.',
  },
  {
    id: 'text',
    title: 'Text & Dokumente',
    tone: 'text',
    icon: <FileText size={19} strokeWidth={2} />,
    rows: [
      { label: 'Rein', formats: SUPPORTED_LABELS.textInputs },
      { label: 'Wird zu', formats: SUPPORTED_LABELS.textOutputs },
    ],
    note: 'DOCX, ODT, PPTX, EPUB und HTML werden mit Überschriften, Absätzen, Listen, Tabellen und Links gelesen und als Text, Markdown oder HTML ausgegeben; HTML zusätzlich mit Zitaten und Codeblöcken. Bei DOCX und ODT werden Fußnoten als Anmerkung übernommen, bei PPTX Folientitel und Sprechernotizen, bei EPUB das Inhaltsverzeichnis übersprungen. Layout, Bilder und Grafiken gehen verloren.',
  },
  {
    id: 'subtitle',
    title: 'Untertitel',
    tone: 'subtitle',
    icon: <Captions size={19} strokeWidth={2} />,
    rows: [
      { label: 'Rein', formats: SUPPORTED_LABELS.subtitleInputs },
      { label: 'Wird zu', formats: SUPPORTED_LABELS.subtitleOutputs },
    ],
    note: 'Untertitel behalten ihre Zeitangaben und Texte. ASS und SSA werden gelesen; aus Untertiteln wird auch reiner Text.',
  },
  {
    id: 'data',
    title: 'Daten',
    tone: 'data',
    icon: <Braces size={19} strokeWidth={2} />,
    rows: [
      { label: 'Rein', formats: SUPPORTED_LABELS.dataInputs },
      { label: 'Wird zu', formats: SUPPORTED_LABELS.dataOutputs },
    ],
    note: 'Tabellen werden als CSV, TSV, JSON, YAML, XML, HTML oder XLSX ausgegeben. XLSX erhält fett gesetzte Überschriften, Spaltenbreiten, Filter und gefrorene Kopfzeilen; Zahlen und Wahrheitswerte bleiben echte Werte. Bei CSV und TSV gilt die erste Zeile als Überschrift. XLSX mit mehreren Blättern kommt als Blatt-Spalte in CSV/TSV oder je Blatt benannt.'
  },
];

export function FormatsDialog({ open, onClose }: FormatsDialogProps) {
  const dialogRef = useRef<HTMLDialogElement>(null);

  useEffect(() => {
    const dialog = dialogRef.current;
    if (!dialog) return;
    if (open) {
      if (!dialog.open) dialog.showModal();
    } else if (dialog.open) {
      dialog.close();
    }
  }, [open]);

  const handleBackdrop = (event: MouseEvent<HTMLDialogElement>) => {
    if (event.target === dialogRef.current) onClose();
  };

  return (
    <dialog
      ref={dialogRef}
      className="dialog"
      aria-labelledby="formats-title"
      onClose={onClose}
      onMouseDown={handleBackdrop}
    >
      <div className="dialog-card">
        <header className="dialog-head">
          <div>
            <p className="dialog-kicker">Formate & Hinweise</p>
            <h2 id="formats-title">Was Converter umwandeln kann</h2>
          </div>
          <button type="button" className="icon-btn dialog-close" onClick={onClose} aria-label="Dialog schließen">
            <X size={18} strokeWidth={2.2} />
          </button>
        </header>

        <div className="dialog-body">
          <div className="format-sections">
            {SECTIONS.map((section) => (
              <section key={section.id} className="format-section">
                <div className="format-section-head">
                  <span className={`tile-icon tile-${section.tone}`} aria-hidden="true">
                    {section.icon}
                  </span>
                  <h3>{section.title}</h3>
                </div>
                <dl className="format-rows">
                  {section.rows.map((row) => (
                    <div key={row.label} className="format-row">
                      <dt>{row.label}</dt>
                      <dd>
                        <span className="chip-list">
                          {row.formats.map((format) => (
                            <span key={format} className="format-pill format-pill-soft">
                              {format}
                            </span>
                          ))}
                        </span>
                      </dd>
                    </div>
                  ))}
                </dl>
                <p className="format-note">{section.note}</p>
              </section>
            ))}
          </div>

          <section className="dialog-notes" aria-labelledby="notes-title">
            <h3 id="notes-title">Gut zu wissen</h3>
            <ul>
              <li>Deine Dateien bleiben auf diesem PC. Es gibt keine Uploads und keine Anmeldung.</li>
              <li>
                Höchste Qualität ist Standard: Bilder behalten ihre Größe und werden mit 100 % gespeichert
                (WebP und AVIF ohne Transparenz verlustfrei), Audio mit 320 kbit/s, und passende Codecs werden
                ohne Neukodierung übernommen.
              </li>
              <li>Bei GIF, animierten WebP-Dateien und mehrseitigen TIFFs wird das erste Bild übernommen.</li>
              <li>JPG kennt keine Transparenz. Durchsichtige Bereiche werden weiß.</li>
              <li>Unter den Ergebnissen lässt sich einstellen, ob beim Speichern jedes Mal gefragt wird, ob Ergebnisse neben der Originaldatei landen oder ob ein fester Ordner verwendet wird.</li>
              <li>Alternative Endungen wie JPG→JPEG, TIFF→TIF, HTML→HTM, MD→MARKDOWN, M2TS→MTS oder INI→PROPERTIES werden erkannt.</li>
              <li>HEIC, PSD, EXR und weitere Spezialformate werden intern umgerechnet. Das kann einen Moment dauern.</li>
            </ul>
          </section>
        </div>

        <footer className="dialog-foot">
          <button type="button" className="btn btn-primary" onClick={onClose}>
            Alles klar
          </button>
        </footer>
      </div>
    </dialog>
  );
}
