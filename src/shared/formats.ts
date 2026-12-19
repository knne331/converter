import type { CategoryId, ConversionSettings } from './types';

export interface CategoryInfo {
  id: CategoryId;
  label: string;
  hint: string;
}

export const CATEGORIES: CategoryInfo[] = [
  {
    id: 'visual',
    label: 'Bilder & PDF',
    hint: 'JPG, PNG, WebP, GIF, HEIC, PDF, ICO',
  },
  {
    id: 'audio',
    label: 'Audio',
    hint: 'MP3, WAV, OGG, FLAC, M4A',
  },
  {
    id: 'video',
    label: 'Video',
    hint: 'MP4, MKV, MOV, WebM, AVI, GIF, MP3',
  },
  {
    id: 'text',
    label: 'Text & Dokumente',
    hint: 'TXT, MD, HTML, RTF, DOCX, ODT, EPUB, PPTX',
  },
  {
    id: 'subtitle',
    label: 'Untertitel',
    hint: 'SRT, VTT, ASS',
  },
  {
    id: 'data',
    label: 'Daten',
    hint: 'JSON, YAML, TOML, XML, CSV, INI, XLSX',
  },
];

export const CATEGORY_BY_ID: Record<CategoryId, CategoryInfo> = {
  visual: CATEGORIES[0],
  audio: CATEGORIES[1],
  video: CATEGORIES[2],
  text: CATEGORIES[3],
  subtitle: CATEGORIES[4],
  data: CATEGORIES[5],
};

/** File extensions are mapped to one canonical name before anything else happens. */
export const FORMAT_ALIASES: Record<string, string> = {
  jpeg: 'jpg',
  jpe: 'jpg',
  jfif: 'jpg',
  tif: 'tiff',
  heif: 'heic',
  apng: 'png',
  yml: 'yaml',
  oga: 'ogg',
  aif: 'aiff',
  m4b: 'm4a',
  m4r: 'm4a',
  aifc: 'aiff',
  adts: 'aac',
  snd: 'au',
  ndjson: 'jsonl',
  htm: 'html',
  xhtml: 'html',
  markdown: 'md',
  properties: 'ini',
  j2k: 'jp2',
  jpx: 'jp2',
  jpf: 'jp2',
  jpm: 'jp2',
  mts: 'm2ts',
  m2t: 'm2ts',
  ogm: 'ogv',
  f4v: 'mp4',
  docm: 'docx',
  dotx: 'docx',
  ott: 'odt',
  ssa: 'ass',
};

export const VISUAL_INPUTS = [
  'jpg',
  'png',
  'webp',
  'avif',
  'gif',
  'tiff',
  'bmp',
  'svg',
  'heic',
  'pdf',
  'tga',
  'psd',
  'qoi',
  'pcx',
  'ppm',
  'pgm',
  'pbm',
  'exr',
  'hdr',
  'sgi',
  'dds',
  'dpx',
  'jp2',
  'jls',
  'pfm',
  'pam',
  'wbmp',
  'xbm',
  'xpm',
  'xwd',
  'fits',
  'ico',
] as const;

export const IMAGE_OUTPUTS = [
  'jpg',
  'png',
  'webp',
  'avif',
  'tiff',
  'gif',
  'bmp',
  'pdf',
  'tga',
  'qoi',
  'pcx',
  'ppm',
  'exr',
  'sgi',
  'dpx',
  'jp2',
  'ico',
] as const;

export const PDF_OUTPUTS = [
  'jpg',
  'png',
  'webp',
  'avif',
  'tiff',
  'gif',
  'bmp',
  'tga',
  'qoi',
  'pcx',
  'ppm',
  'exr',
  'sgi',
  'dpx',
  'jp2',
] as const;

export const AUDIO_INPUTS = [
  'mp3',
  'wav',
  'ogg',
  'm4a',
  'aac',
  'flac',
  'opus',
  'aiff',
  'wma',
  'amr',
  'mka',
  'ac3',
  'eac3',
  'ape',
  'wv',
  'tta',
  'caf',
  'au',
  'voc',
  'dsf',
  'dts',
  'spx',
  'mp2',
] as const;

export const AUDIO_OUTPUTS = [
  'mp3',
  'wav',
  'ogg',
  'opus',
  'flac',
  'm4a',
  'aac',
  'aiff',
  'wma',
  'ac3',
  'eac3',
  'mp2',
  'mka',
  'caf',
  'au',
  'wv',
  'tta',
  'spx',
  'voc',
] as const;

export const VIDEO_INPUTS = [
  'mp4',
  'm4v',
  'mov',
  'mkv',
  'webm',
  'avi',
  'wmv',
  'flv',
  'mpg',
  'mpeg',
  '3gp',
  '3g2',
  'ts',
  'm2ts',
  'vob',
  'asf',
  'ogv',
  'm2v',
  'nut',
  'rm',
  'ivf',
  'y4m',
  'mxf',
  'dv',
] as const;

export const VIDEO_OUTPUTS = [
  'mp4',
  'mkv',
  'mov',
  'webm',
  'avi',
  'wmv',
  'flv',
  'mpg',
  'ts',
  '3gp',
  'ogv',
  'gif',
] as const;

export const TEXT_INPUTS = ['txt', 'md', 'html', 'log', 'rtf', 'docx', 'odt', 'epub', 'pptx'] as const;
export const TEXT_OUTPUTS = ['txt', 'md', 'html'] as const;

export const SUBTITLE_INPUTS = ['srt', 'vtt', 'ass'] as const;
export const SUBTITLE_OUTPUTS = ['srt', 'vtt', 'txt'] as const;

export const DATA_INPUTS = ['json', 'jsonl', 'yaml', 'toml', 'xml', 'csv', 'tsv', 'ini', 'xlsx'] as const;
export const DATA_OUTPUTS = ['json', 'jsonl', 'yaml', 'toml', 'xml', 'csv', 'tsv', 'ini', 'xlsx'] as const;

export const DEFAULT_SETTINGS: ConversionSettings = {
  quality: 100,
  maxWidth: null,
  pdfScale: 4,
  bitrate: 320,
  indent: 2,
  pages: '',
};

export function normalizeFormat(raw: string): string {
  const lower = raw.replace(/^\./, '').trim().toLowerCase();
  return FORMAT_ALIASES[lower] ?? lower;
}

const THUMBNAIL_FORMATS = new Set(['jpg', 'png', 'webp', 'avif', 'gif', 'tiff', 'bmp', 'svg', 'heic']);

export function hasImageThumbnail(format: string): boolean {
  return THUMBNAIL_FORMATS.has(normalizeFormat(format));
}

export function formatLabel(format: string): string {
  return normalizeFormat(format).toUpperCase();
}

export function outputOptionsFor(category: CategoryId, inputFormat: string): string[] {
  const input = normalizeFormat(inputFormat);
  if (category === 'visual') {
    // Animated GIF files can also be converted into video formats.
    if (input === 'gif') {
      return [
        ...IMAGE_OUTPUTS.filter((item) => item !== input),
        ...VIDEO_OUTPUTS.filter((item) => item !== input),
      ];
    }
    const pool = input === 'pdf' ? PDF_OUTPUTS : IMAGE_OUTPUTS;
    return pool.filter((item) => item !== input);
  }
  if (category === 'audio') {
    return AUDIO_OUTPUTS.filter((item) => item !== input);
  }
  if (category === 'video') {
    // Videos can also be used as an audio source (for example MP4 -> MP3).
    return [...VIDEO_OUTPUTS, ...AUDIO_OUTPUTS].filter((item) => item !== input);
  }
  if (category === 'text') {
    return TEXT_OUTPUTS.filter((item) => item !== input);
  }
  if (category === 'subtitle') {
    return SUBTITLE_OUTPUTS.filter((item) => item !== input);
  }
  return DATA_OUTPUTS.filter((item) => item !== input);
}

export function defaultTargetFor(category: CategoryId, inputFormat: string): string {
  const input = normalizeFormat(inputFormat);
  let preferred: string;

  if (category === 'visual') {
    if (input === 'pdf') preferred = 'png';
    else if (input === 'png') preferred = 'jpg';
    else if (input === 'webp') preferred = 'png';
    else if (input === 'avif' || input === 'tiff' || input === 'heic') preferred = 'jpg';
    else if (input === 'jpg') preferred = 'png';
    else preferred = 'png';
  } else if (category === 'audio') {
    preferred = input === 'mp3' ? 'wav' : 'mp3';
  } else if (category === 'video') {
    preferred = input === 'mp4' ? 'mkv' : 'mp4';
  } else if (category === 'text') {
    if (input === 'md') preferred = 'html';
    else if (input === 'txt') preferred = 'md';
    else preferred = 'txt';
  } else if (category === 'subtitle') {
    preferred = input === 'srt' ? 'vtt' : 'srt';
  } else {
    preferred = input === 'json' ? 'csv' : 'json';
  }

  const options = outputOptionsFor(category, input);
  if (options.includes(preferred)) return preferred;
  return options[0] ?? preferred;
}

/** Formats that can contain transparent pixels. */
export function canHaveTransparency(format: string): boolean {
  return [
    'png',
    'webp',
    'avif',
    'gif',
    'svg',
    'heic',
    'tiff',
    'bmp',
    'ico',
    'tga',
    'qoi',
    'exr',
    'sgi',
    'dpx',
    'jp2',
    'psd',
  ].includes(normalizeFormat(format));
}

export function isLossyImageTarget(target: string): boolean {
  return ['jpg', 'webp', 'avif'].includes(normalizeFormat(target));
}

// Extensions that are lossless in practice. Containers that can hold either
// lossy or lossless codecs (m4a, ogg, mka, caf, au) stay visible in the UI; the
// backend decides from the probed codec whether the bitrate is used.
const AUDIO_LOSSLESS_INPUTS = ['wav', 'flac', 'aiff', 'wv', 'tta', 'ape', 'dsf'] as const;

export function isLossyAudioTarget(target: string, inputFormat?: string): boolean {
  const normalized = normalizeFormat(target);
  if (!['mp3', 'ogg', 'opus', 'm4a', 'aac', 'wma', 'ac3', 'eac3', 'mp2'].includes(normalized)) {
    return false;
  }
  if (
    inputFormat &&
    (normalized === 'm4a' || normalized === 'ogg') &&
    (AUDIO_LOSSLESS_INPUTS as readonly string[]).includes(normalizeFormat(inputFormat))
  ) {
    return false;
  }
  return true;
}

export interface SettingFile {
  category: CategoryId;
  format: string;
  target: string;
}

/** Single source of truth for which settings affect a file (UI visibility and reset). */
export function settingAppliesToFile(file: SettingFile, key: keyof ConversionSettings): boolean {
  const format = normalizeFormat(file.format);
  const target = normalizeFormat(file.target);
  if (key === 'quality') {
    return (
      file.category === 'visual' &&
      (isLossyImageTarget(target) || (target === 'pdf' && format === 'jpg'))
    );
  }
  if (key === 'maxWidth') {
    // GIF from an image/PDF is encoded by the image pipeline, which applies maxWidth;
    // other video outputs (and GIF from animated GIF input) go through the video pipeline.
    return (
      file.category === 'visual' &&
      (target === 'gif' || !(VIDEO_OUTPUTS as readonly string[]).includes(target))
    );
  }
  if (key === 'pdfScale') return file.category === 'visual' && format === 'pdf';
  if (key === 'pages') return file.category === 'visual' && format === 'pdf';
  if (key === 'bitrate') {
    return (
      (file.category === 'audio' || file.category === 'video') &&
      isLossyAudioTarget(target, format)
    );
  }
  if (key === 'indent') {
    return file.category === 'data' && ['json', 'yaml', 'xml'].includes(target);
  }
  return true;
}

export const SUPPORTED_LABELS = {
  visualInputs: [...VISUAL_INPUTS].map(formatLabel),
  imageOutputs: [...IMAGE_OUTPUTS].map(formatLabel),
  pdfOutputs: [...PDF_OUTPUTS].map(formatLabel),
  audioInputs: [...AUDIO_INPUTS].map(formatLabel),
  audioOutputs: [...AUDIO_OUTPUTS].map(formatLabel),
  videoInputs: [...VIDEO_INPUTS].map(formatLabel),
  videoOutputs: [...VIDEO_OUTPUTS].map(formatLabel),
  textInputs: [...TEXT_INPUTS].map(formatLabel),
  textOutputs: [...TEXT_OUTPUTS].map(formatLabel),
  subtitleInputs: [...SUBTITLE_INPUTS].map(formatLabel),
  subtitleOutputs: [...SUBTITLE_OUTPUTS].map(formatLabel),
  dataInputs: [...DATA_INPUTS].map(formatLabel),
  dataOutputs: [...DATA_OUTPUTS].map(formatLabel),
};
