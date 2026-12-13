// Metadata only: no history joins, previews, or display-group launch aliases.
export function frequentDirectories(runtime, {query = '', limit = 12} = {}) {
  const projects = new Map(), seen = new Set();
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
  const needle = query.toLowerCase();
  const matches = [...projects.values()].filter(p => [p.path, ...p.aliases].some(a => a.toLowerCase().includes(needle)))
    .sort((a, b) => b.session_count - a.session_count || b.last_used_at - a.last_used_at || a.path.localeCompare(b.path));
  return {directories: matches.slice(0, limit), has_more: matches.length > limit, partial: !runtime.available || Boolean(runtime.partial || runtime.truncated || runtime.owner_view?.partial), note: 'Known paired-device snapshot projects, ranked by session frequency then recency. Not a filesystem listing; the Mac validates existence and launch policy.'};
}
