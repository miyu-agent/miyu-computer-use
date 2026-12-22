
WINDOWS

`launch_app {"name": "计算器"}` takes the name in the Start menu, in the user's language. It starts the app in the background and returns its window. Use "path" to an .exe only for programs that are not in the Start menu: for apps that come with Windows, such as calc.exe, it returns no window and the app comes to the front. "additional_arguments": ["..."] works only with "path"; with a name the arguments are dropped without an error. To open a file, pass it there.
In the user's own browser and in Electron apps, clicks and `set_value` work in the background on controls that are in view. Keys, scrolling and choosing from a drop-down list don't: they need "delivery_mode": "foreground", so ask the user first, or use the separate browser if the page needs no login. Don't get around this with your own UI Automation script, which can bring the window to the front as well.
Firefox can come to the front by itself when it starts. Notepad reopens the user's earlier tabs: open your own file and leave the others alone.
Programs running as administrator don't accept input from here. Neither do the lock screen and UAC prompts.
In LibreOffice and in terminals, background typing is dropped or refused. Write the file directly when you can.
