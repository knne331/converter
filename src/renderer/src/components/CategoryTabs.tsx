import type { KeyboardEvent } from 'react';
import {
  AudioLines,
  Braces,
  Captions,
  Clapperboard,
  FileText,
  Image as ImageIcon,
} from 'lucide-react';
import { CATEGORIES } from '../../../shared/formats';
import type { CategoryId } from '../../../shared/types';

interface CategoryTabsProps {
  active: CategoryId;
  counts: Record<CategoryId, number>;
  disabled: boolean;
  onChange: (category: CategoryId) => void;
}

function TabIcon({ category }: { category: CategoryId }) {
  if (category === 'visual') return <ImageIcon size={21} strokeWidth={2} />;
  if (category === 'audio') return <AudioLines size={21} strokeWidth={2} />;
  if (category === 'video') return <Clapperboard size={21} strokeWidth={2} />;
  if (category === 'text') return <FileText size={21} strokeWidth={2} />;
  if (category === 'subtitle') return <Captions size={21} strokeWidth={2} />;
  return <Braces size={21} strokeWidth={2} />;
}

export function CategoryTabs({ active, counts, disabled, onChange }: CategoryTabsProps) {
  const handleKeyDown = (event: KeyboardEvent<HTMLButtonElement>, index: number) => {
    if (event.key !== 'ArrowRight' && event.key !== 'ArrowLeft') return;
    event.preventDefault();
    const offset = event.key === 'ArrowRight' ? 1 : -1;
    const next = (index + offset + CATEGORIES.length) % CATEGORIES.length;
    onChange(CATEGORIES[next].id);
    window.requestAnimationFrame(() => {
      document.getElementById(`tab-${CATEGORIES[next].id}`)?.focus();
    });
  };

  return (
    <div className="category-tabs" role="tablist" aria-label="Dateityp wählen">
      {CATEGORIES.map((category, index) => {
        const selected = active === category.id;
        const count = counts[category.id];
        return (
          <button
            key={category.id}
            id={`tab-${category.id}`}
            type="button"
            role="tab"
            aria-selected={selected}
            aria-controls="workspace-panel"
            tabIndex={selected ? 0 : -1}
            className={`category-tab category-tab-${category.id}`}
            disabled={disabled}
            onClick={() => onChange(category.id)}
            onKeyDown={(event) => handleKeyDown(event, index)}
          >
            <span className="category-tab-icon">
              <TabIcon category={category.id} />
            </span>
            <span className="category-tab-copy">
              <span className="category-tab-label">
                {category.label}
                {count > 0 && (
                  <span className="category-tab-count" aria-label={`${count} ${count === 1 ? 'Datei' : 'Dateien'}`}>
                    {count}
                  </span>
                )}
              </span>
              <span className="category-tab-hint">{category.hint}</span>
            </span>
          </button>
        );
      })}
    </div>
  );
}
