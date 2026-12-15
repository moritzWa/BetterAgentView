// Metadata only: no history joins, previews, or display-group launch aliases.
export function frequentDirectories(runtime, {query = '', limit = 12} = {}) {
  const projects = new Map(), seen = new Set();
  // Current connectors publish a canonical, security-checked catalog from all
  // unarchived native sessions, independent of dashboard visibility and caps.
  // Old connectors retain an explicitly partial snapshot-only fallback.
  if (runtime.project_catalog) {
    for (const row of runtime.project_catalog.directories) {
      const display_name = row.path.split('/').filter(Boolean).at(-1);
      if (display_name) projects.set(row.path, {...row, display_name});
    }
  } else {
  for (const row of [...(runtime.statuses ?? []), ...(runtime.owner_view?.sessions ?? [])]) {
    const path = row.directory;
    if (typeof path !== 'string' || !path.startsWith('/')) continue;
    const key = `${row.session_id}|${path}`;
    if (seen.has(key)) continue;
    seen.add(key);
    let project = projects.get(path);
    if (!project) {
      const display_name = path.split('/').filter(Boolean).at(-1);
      if (!display_name) continue;
      const spoken = display_name.replace(/[-_]+/g, ' ');
      // Do not infer an owner's home from cloud path strings. Tilde is expanded
      // only by the paired native connector.
      project = {path, display_name, aliases: [...new Set([display_name, spoken])], session_count: 0, last_used_at: 0};
      projects.set(path, project);
    }
    project.session_count++;
    project.last_used_at = Math.max(project.last_used_at, Number(row.updated_at) || 0);
  }
  }
  const needle = query.toLowerCase();
  const matches = [...projects.values()].filter(p => [p.path, ...p.aliases].some(a => a.toLowerCase().includes(needle)))
    .sort((a, b) => b.session_count - a.session_count || b.last_used_at - a.last_used_at || a.path.localeCompare(b.path));
  return {directories: matches.slice(0, limit), has_more: matches.length > limit, partial: !runtime.available || !runtime.project_catalog || Boolean(runtime.project_catalog.partial), note: runtime.project_catalog ? 'Canonical allowed projects from all unarchived paired-device sessions, including hidden, paused and scheduled projects. Ranked by session frequency then recency, not launch count. Aliases are lookup hints, not unique identities; use the canonical path after lookup. Filesystem policy is rechecked on launch.' : 'Legacy connector: partial visible snapshot projects only. Hidden, paused or older projects may be missing. Use list_sessions with query, view=all and detail=true for recovery. The Mac validates launch policy.'};
}
