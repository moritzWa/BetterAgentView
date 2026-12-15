//! The slide tour opened by `/tour` and shown once after guided setup.

pub struct Slide {
    pub title: &'static str,
    /// Text between backticks renders as a key.
    pub body: &'static [&'static str],
    /// Drawn only when the popup is wide enough to keep it unwrapped.
    pub diagram: &'static [&'static str],
}

pub const DIAGRAM_WIDTH: usize = 56;

pub const SLIDES: &[Slide] = &[
    Slide {
        title: "Welcome to BetterAgentView",
        body: &[
            "One list for every coding agent you run: Claude Code, Codex, OpenCode, Cursor and more.",
            "",
            "See which are working, which are waiting for you, and which finished.",
            "",
            "BetterAgentView is the dashboard. It sits in front of your agents and does not replace them.",
        ],
        diagram: &[],
    },
    Slide {
        title: "Open a session",
        body: &[
            "Pick a row with `↑` `↓`, then press `Enter` or `→`.",
            "",
            "You are now inside that agent's own screen: Codex, Claude Code, OpenCode or whichever it is. That screen belongs to the agent, not to BetterAgentView.",
            "",
            "Leaving does not stop the agent. It keeps working.",
            "",
            "By default only sessions you start from here are listed. One running in another terminal window stays there.",
        ],
        diagram: &[],
    },
    Slide {
        title: "Getting back",
        body: &[
            "If you pressed `←` and landed on a list of sessions, that is BetterAgentView. It is not part of Codex or Claude. This is on purpose.",
            "",
            "Any time, press `F7` (on a Mac keyboard, hold `Fn` too).",
            "Or press `←` twice when the cursor is at the edge of the input box. OpenCode and Claude Code need one `←` on an empty prompt.",
            "",
            "`Enter` on the same row goes back into the session where you left it.",
        ],
        diagram: &[
            "  BetterAgentView ── Enter ────▶ the agent's own screen",
            "  (session list)  ◀─ F7 or ← ← ─ (Codex, Claude Code, …)",
        ],
    },
    Slide {
        title: "Start, search, shortcuts",
        body: &[
            "Type anything to start a new task. `Tab` picks the harness, `Shift+Tab` the model.",
            "",
            "`Ctrl+G` or `Cmd+P` searches every session by name or by words from the chat.",
            "",
            "Click the subscription total at the top to see every account, and the heavy jobs count beside it to see the queue. Click again to close.",
            "",
            "`?` lists all shortcuts. `/tour` shows this tour again.",
        ],
        diagram: &[],
    },
];
