# Work-only browsing

Hide personal sessions without stopping their agents. First follow the
[repo setup in the README](../README.md#work-only-browsing).

Run `betteragentview view toggle` from another terminal to try it. From a personal native
chat, BetterAgentView switches to the last work chat you opened, or the first available
work chat. If none is available, it shows an empty work-only overview. From the
overview, it stays on the overview. Toggling back restores your previous chat or
draft. Arrow navigation stays unchanged.

Work-only browsing is a desktop filter, not an access control. A paired MCP or
voice client can still discover and act on eligible personal sessions. Existing
client permissions and session visibility rules still apply. The paired-owner
snapshot behind `list_visible_sessions` is built from native OpenCode state and
never reads the desktop cache, so Work-only does not change what it lists or
counts. Starting a session in a directory outside the work roots does not depend
on list membership or on this filter.

`betteragentview view work` always enables work-only browsing; `betteragentview view all`
always shows every session.

The opposite view hides work: `betteragentview view toggle-personal` switches to
personal-only browsing and back, and `betteragentview view personal` always enables
it. Personal-only shows every session outside the work roots (and SSH hosts) and
hides the work ones. Switching straight from Work only to Personal only works too;
toggling either one off returns to every session. Private artifact tabs stay
open in Personal only, since only Work only hides them. The mode persists across dashboard restarts. No repos
count as work until you configure them. Use absolute paths, not `~` or `$HOME`
inside the JSON. If you set `XDG_CONFIG_HOME`, put the config under that directory
instead of `~/.config`.

## Global shortcut on macOS

You can use [Karabiner-Elements](https://karabiner-elements.pqrs.org/) to run the
command globally. No BetterAgentView companion app or Hammerspoon is needed.

1. Run `command -v betteragentview` to find the installed command's absolute path.
2. Save the JSON below as
   `~/.config/karabiner/assets/complex_modifications/agentview-work-view.json`.
   Create the parent directory if needed. Replace the example executable path
   with the one from step 1. This adds a rule; don't replace your main
   `karabiner.json`.
3. In Karabiner-Elements, open **Complex Modifications**, choose **Add predefined
   rule**, and enable **BetterAgentView: toggle work-only browsing**.

```json
{
  "title": "BetterAgentView work-only browsing",
  "rules": [
    {
      "description": "BetterAgentView: toggle work-only browsing",
      "manipulators": [
        {
          "type": "basic",
          "from": {"key_code": "f8"},
          "to": [
            {
              "shell_command": "\"/Users/alex/.local/bin/agentview\" view toggle",
              "repeat": false
            }
          ]
        }
      ]
    }
  ]
}
```

This example uses **F8** (Fn+F8 on keyboards whose top row controls media).
Choose another binding if you already use it. Press it while a browser or another
app has focus: BetterAgentView switches in the background without typing into that app.
Press it again to switch back. It leaves other apps and unmanaged browser tabs alone.
For the personal-only view, add a second rule that runs `view toggle-personal` on
another key.

If your dashboard uses a custom `XDG_STATE_HOME`, set the same value in the
shortcut's shell command so both use the same saved mode.

## Private HTML artifacts and local apps on macOS

An OpenCode shell wrapper can pass local HTML or SVG paths or loopback web URLs to

    betteragentview open-artifact -- /path/to/artifact.html
    betteragentview open-artifact -- http://127.0.0.1:8765/

Use the existing session environment, including `OPENCODE_SESSION_ID`. The command
looks up the originating project, not the artifact's output folder. If the
command prints `work`, continue with the usual open behavior. If it prints
`private`, BetterAgentView handled the open. If it fails, report the error rather
than opening the file in an unmanaged tab. Add `--background` before `--` to avoid
explicitly activating Chrome.

Private artifacts open as new tabs in your existing Chrome window, never in a new
window (a new window only if Chrome has no normal window open). Work-only closes
only the tabs BetterAgentView created, wherever they are now, and restores them
as new tabs from disk when you return to All Sessions. A tab you dragged into
another window is still found by its id. An artifact requested during Work-only opens when you switch back. The
page reloads; live page state is not preserved. Starting an app server alone
does not register a tab. When sharing a local preview, run the normal shell
open command on its URL. Work-only only affects the tab, never the server.
It covers navigation within the original scheme, host, and port and restores
the original URL. A different origin is treated as unrelated.

macOS may ask for permission to automate Google Chrome. Tabs opened outside the
wrapper, navigated to unrelated content, or restored by Chrome after a
restart are not tracked. Existing tabs at the same URL are untouched. This is
a screen presentation feature, not a way to hide browser history or erase files.
