# Directory sections

Configure visual directory sections in `~/.config/agentview/sections.json`.
`$XDG_CONFIG_HOME/agentview/sections.json` takes precedence when it exists.
If that file is absent, BetterAgentView checks the home-directory fallback,
including when OpenCode sets its own `XDG_CONFIG_HOME`.

```json
{
  "sections": [
    {
      "name": "Projects",
      "directories": ["~/Code/data-leads", "~/Code/example"]
    },
    {
      "name": "Writing",
      "directories": ["~/Documents/Personal/notes"]
    }
  ]
}
```

Sections and directories follow their JSON order. Directory matching uses the
exact display-group root, not a substring or descendant match. Paths must be
absolute or start with `~/`; `~` alone means `$HOME`. Trailing slashes, repeated
separators, `.` and `..` are normalized lexically without accessing the filesystem
or resolving symlinks. Use the root BetterAgentView displays for each group.

Names must be nonblank and contain no control characters. Names must be unique;
a normalized directory may appear only once, including within the same section.
Directory paths cannot contain control characters. Unknown JSON fields and
missing required fields are errors. Empty section and directory lists are valid.
A missing file means no configured sections.

Section titles are not selectable. Click a title to fold its folders away; a
folded title shows `▸` and the number of sessions under it. Folded sections
reopen when you pick one of their sessions from search, and start open again
after a restart.

Drag a folder header with the mouse onto a section title to move that folder to
the end of the section, or onto another folder to place it just before that
folder. Dropping on the Other title unlists it. A drop rewrites
`sections.json` (names and order kept, paths under your home written as `~/`),
so comments and custom formatting in the file are not preserved. A press and
release on a folder header without moving still folds the folder. Dragging is
off while the file is invalid or no sections are configured.

Unlisted directories remain available in the Other group. Configuration changes
reload live; restarting BetterAgentView is not required. Work/personal filtering
is independent of sections: listing a directory here never changes its privacy
classification or bypasses the active filter.

Sections apply to directory view (`Ctrl+S`), not status view. Empty sections are
omitted after filtering. Unlisted directories stay alphabetical under Other;
without configured sections, the list stays alphabetical without an Other heading.
Paused and Scheduled follow the active groups in both views and start collapsed.

Edits are checked once a second. Invalid JSON or invalid settings show a notice
and keep the last valid layout and selection. Fixing the file clears the error.
Deleting the file restores the unsectioned layout.
