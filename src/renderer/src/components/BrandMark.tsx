interface BrandMarkProps {
  size?: number;
}

export function BrandMark({ size = 36 }: BrandMarkProps) {
  return (
    <svg
      className="brand-mark"
      width={size}
      height={size}
      viewBox="0 0 512 512"
      aria-hidden="true"
      focusable="false"
    >
      <defs>
        <linearGradient id="converter-brand-bg" x1="0" y1="0" x2="1" y2="1">
          <stop offset="0" stopColor="#213C32" />
          <stop offset="1" stopColor="#112019" />
        </linearGradient>
      </defs>
      <rect width="512" height="512" rx="116" fill="url(#converter-brand-bg)" />
      <g fill="none" strokeLinecap="round" strokeLinejoin="round" strokeWidth="48">
        <path d="M132 192 H 348" stroke="#FFFFFF" />
        <path d="M300 140 L 352 192 L 300 244" stroke="#FFFFFF" />
        <path d="M380 320 H 164" stroke="#D8F06B" />
        <path d="M212 268 L 160 320 L 212 372" stroke="#D8F06B" />
      </g>
    </svg>
  );
}
