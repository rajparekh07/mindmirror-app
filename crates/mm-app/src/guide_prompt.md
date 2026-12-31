Set yourself up as my agent in mindmirror, a notes app on this Mac. It starts an agent with a command that speaks the Agent Client Protocol (ACP) over stdin and stdout, and keeps its agents in this JSON file:
{settings}

1. Find the entry for yourself here:
{agents}
If you're not one of these, write your own in the same form, with the command your documentation gives for running you as an ACP agent. If there isn't one, stop and tell me.
2. Check that the command's program is on this Mac (for npx that's Node.js, and there's no need to run the package). If it's missing, or you're not signed in, tell me what to do and stop. Don't install anything yourself.
3. In the file, add your entry to "agents", with only the fields shown above, if none there has its "id", and set "default_agent" to that "id". Leave everything else in the file as it is. If the file is missing or isn't valid JSON, stop and tell me. mindmirror can stay open: it picks up the change.

Change nothing else on this Mac. When you're done, tell me to go back to mindmirror and press ⌘Return on a line.
