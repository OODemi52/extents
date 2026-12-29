// The listbox's active descendant must stay mounted when the user scrolls
// away from the selection. Keep just that option beyond the rendered range.
export function includeActiveOption(indices: number[], active: number) {
  if (active < 0 || indices.length === 0) return indices;
  if (active < indices[0]) return [active, ...indices];
  if (active > indices[indices.length - 1]) return [...indices, active];

  return indices;
}
