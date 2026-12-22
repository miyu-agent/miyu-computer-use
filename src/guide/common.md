Operating desktop apps with the `computer` tool

Each call is {"tool": NAME, "args": {...}}. Below, `click {...}` is short for {"tool": "click", "args": {...}}.
`list {}` names every tool, `describe {"name": "click"}` gives one tool's arguments.

THE USUAL ROUND

1. Find the window: `list_windows {}`, or start the app with `launch_app {"name": "..."}`. Keep `pid` and `window_id`; every later call needs both. If `launch_app` returns no window, call `list_windows` again after a moment. Don't launch twice.
2. Read it: `get_window_state {"pid": P, "window_id": W}`. The reply lists the controls as rows like `[14] Button "Save"` and has a `snapshot_id`. In a large window, pass "query": "save|open" to get matching rows only.
3. Act and see the result in one call:
   run_steps {"pid": P, "window_id": W, "observe": {}, "steps": [
     {"set_value": {"role": "Edit", "name": "City", "value": "Lima"}},
     {"click": {"role": "Button", "name": "Submit"}}]}
   Steps name a control by the role and name shown in the rows. They stop at the first failure. `observe` returns what changed.
4. Check the outcome before you report it.

A row can also be named by token: "element_token": "<snapshot_id>:14". Tokens expire when the window is read again.

TEXT AND KEYS

`set_value` replaces the whole content of a field. `type_text` inserts, and in the background it can land at the start of the text rather than the end.
`press_key {"key": "return"}`, `hotkey {"keys": ["ctrl", "s"]}`. If a shortcut is refused in the background, use the menu item or button for it.
In menus, click the menu first and its item in the next step.

SCREENSHOTS

Rows come without a picture. Add "include_screenshot": true when the rows are empty or unclear, or when the look matters: games, canvases and some custom-drawn apps have no rows at all.
To click a spot in the picture, pass its pixels: click {"pid": P, "window_id": W, "x": 120, "y": 48}. Take a new picture after the window moves or changes size.

WEB PAGES

For a page that doesn't need the user's login, start a separate empty browser: `browser_prepare {"allow_launch": true, "profile": {"mode": "isolated_new"}}`. Bind its window with `get_browser_state {"pid": P, "window_id": W}`, open the page with `browser_navigate` (http and https only), then read with `get_browser_state` and act with `browser_click`, `browser_type`, `browser_select`. Its window opens in front of the user's; after that it works in the background.
The browser_* tools can't attach to the user's own browser. Work with its window like any other app's.
The first read of a browser window often shows only its toolbar and tabs, or no rows at all. Wait a second or two and read it again to get the page.

BACKGROUND AND FOREGROUND

Actions go to the window in the background and leave the user's focus and cursor where they are. An app can still bring itself to the front, mostly while it starts. You are not told when that happens. So never write in your report that the user's focus, mouse or front window was left alone: say what you did and what the window shows.
"delivery_mode": "foreground" brings the window to the front for that action and can take the user's focus and pointer.

READING THE REPLY

"Sent, effect not verified"   The input was sent, but it may have missed. Read the window again before you go on. Common with web page controls that are scrolled out of view: scroll there first.
background_unavailable        Nothing was sent. The reply says what else to try.
invalid_arguments             The reply lists the accepted names.
A stale token or window       Read the window again, or call `list_windows`.

A call that failed halfway may have done its first steps. Look before you repeat it.

More: `get_guide {"topic": "browser"}`; topics are overview, drag, permissions, batching, menus. They write calls as shell commands; use the same names and arguments here.
