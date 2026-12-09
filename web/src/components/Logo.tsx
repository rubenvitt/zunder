// The Zunder mark: a single-line flame on an ink square. Follows the theme (ink on paper,
// paper on ink in dark mode), no gradients.

export function Logo(props: { size?: number }) {
  return (
    <svg class="logo-mark" width={props.size ?? 24} height={props.size ?? 24} viewBox="0 0 64 64" aria-hidden="true">
      <rect width="64" height="64" rx="12" fill="var(--text)" />
      <path
        transform="translate(-6.4 -6.4) scale(1.2)"
        fill="none"
        stroke="var(--bg)"
        stroke-width="2.8"
        stroke-linejoin="round"
        d="M33 11c2 9 13 14 13 27a14 14 0 0 1-28 0c0-7 3.5-11.5 7.5-14.5.3 5 2.3 7.6 5 8.6C29 23.5 30 16.5 33 11Z"
      />
    </svg>
  );
}
