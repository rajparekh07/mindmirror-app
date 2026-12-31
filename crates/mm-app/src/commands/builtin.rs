//! The built-in slash commands and the prompts they send.
//!
//! Each prompt is written for an agent that has mindmirror's tools (`ui_show`, `note_read`,
//! `note_propose_edit`) and its component reference. It says what to make, with which
//! components, and what to leave out. What the command is about (the words typed after it, the
//! line, the selection or the note) and the rule for its [`Shape`] are added when it runs (see
//! [`super::message`]), so a prompt here holds neither.
//!
//! Tools, components and Canvas functions are named in backticks; a test checks every one exists
//! in mm-mcp and mm-ui, so a prompt can't name something an agent doesn't have.

use super::{Group, Shape, Takes};

/// One built-in command.
pub struct Builtin {
    pub name: &'static str,
    /// What it does, beside its name in the menu.
    pub title: &'static str,
    /// What the agent window asks for when the command needs words.
    pub hint: &'static str,
    /// Other words that find it in the menu.
    pub aliases: &'static [&'static str],
    pub group: Group,
    pub takes: Takes,
    pub shape: Shape,
    pub prompt: &'static str,
}

use Group::{Make, Plan, Think, Write};
use Shape::{Card, Edit, Text};
use Takes::{Note, Subject, Words};

pub const BUILTINS: &[Builtin] = &[
    // ----------------------------------------------------------------------------- Make
    Builtin {
        name: "canvas",
        title: "Draw or animate anything",
        hint: "What should it draw?",
        aliases: &["draw", "sketch", "animate", "picture", "illustration"],
        group: Make,
        takes: Subject,
        shape: Card,
        prompt: "Draw this as one `Canvas`, designed for exactly this subject. Pick the form \
that shows it best: an illustration, a diagram, a picture of the data, an animation or something \
I can play with. If it should move, define `onFrame` and keep time in state. If touching it \
should do something, handle clicks, moves and keys in `onEvent`. Draw it in the script's \
`render`, so it fills the width it gets, and make it 240 to 480 points high. Leave the \
background transparent and use `size.dark` so it reads in light and in dark. Label the parts \
that matter inside the drawing, with real names and numbers, in text of 12 points or more that \
nothing overlaps or cuts off.",
    },
    Builtin {
        name: "chart",
        title: "Plot numbers",
        hint: "What should it plot?",
        aliases: &["graph", "plot", "bar", "pie", "line"],
        group: Make,
        takes: Subject,
        shape: Card,
        prompt: "Plot these numbers with one `Chart`. Choose the kind that answers the question \
in them: bar to compare things, line or area for change over time, pie or donut for parts of a \
whole with six parts at most. Put the rows in the data model and bind `data` to them, so the \
chart can be updated later. The label says what it shows and in which unit. Use only numbers I \
gave you or that the note holds. If I asked for public figures, look them up and name the \
source and its date in a caption `Typography` under the chart. Never make a number up: if there \
are none to plot, say so in one sentence instead of showing a chart.",
    },
    Builtin {
        name: "diagram",
        title: "Boxes and arrows for how it works",
        hint: "What should it show?",
        aliases: &["flowchart", "flow", "architecture", "process"],
        group: Make,
        takes: Subject,
        shape: Card,
        prompt: "Draw a diagram of this with one `Canvas`. First work out the parts and how they \
connect, then lay them out left to right or top to bottom so that arrows don't cross boxes and \
no text is cut off. Draw it in the script's `render` from a list of nodes and arrows, using the \
width it gets and `size.dark`. Use rounded boxes, thin lines, text of 13 points or more and one \
accent colour for the main path. Label an arrow only when the connection isn't obvious. Keep it \
to the 12 parts that matter most.",
    },
    Builtin {
        name: "mindmap",
        title: "Branch an idea out",
        hint: "What goes in the middle?",
        aliases: &["map", "brainmap", "branches"],
        group: Make,
        takes: Subject,
        shape: Card,
        prompt: "Make a mind map of this with one `Canvas`: the subject in the middle, 4 to 7 \
main branches around it and 2 to 5 short ideas on each. Keep the tree in the script and lay it \
out in `render` for the width it gets, so that no two labels overlap. Give each branch its own \
soft colour that reads in light and dark (`size.dark`). In `onEvent`, clicking a main branch \
folds it or opens it again. Labels are one to four words, specific to this subject.",
    },
    Builtin {
        name: "table",
        title: "Rows and columns",
        hint: "What goes in it?",
        aliases: &["grid", "spreadsheet", "rows", "columns"],
        group: Make,
        takes: Subject,
        shape: Card,
        prompt: "Put this in one `Table`. Pick the columns that let me compare or look things \
up, six at most, with short headings. One thing per row, in the order that's most useful, with \
units in the heading and numbers as numbers. Leave a cell empty when you don't know its value.",
    },
    Builtin {
        name: "checklist",
        title: "Things to tick off",
        hint: "A checklist for what?",
        aliases: &["list", "check", "packing"],
        group: Make,
        takes: Subject,
        shape: Card,
        prompt: "Make a checklist for this: a `Column` of `CheckBox`es, each bound to its own \
path in the data model and unticked unless I said it's done. Each one is a single concrete thing \
to do or bring, in the order I'd do it. When there are more than eight, group them under short \
`Typography` subtitles. Make it specific to my case and leave out what goes without saying.",
    },
    Builtin {
        name: "form",
        title: "Fields to fill in",
        hint: "What should it collect?",
        aliases: &["fields", "input", "survey"],
        group: Make,
        takes: Subject,
        shape: Card,
        prompt: "Build a form for this in one `Card`. Use the field that fits each answer: \
`TextField` for words, `NumberField` for amounts, `DateTimeInput` for dates, `Select` or \
`ChoicePicker` for a known set of choices, `Switch` for yes or no. Ask only for what's needed, \
in the order someone would answer, and fill in what I've already told you. End with one primary \
`Button` that says what happens when I press it and sends every value in its event. When it's \
pressed, do that thing with the values.",
    },
    Builtin {
        name: "board",
        title: "Turn the note into a board",
        hint: "How should it be sorted?",
        aliases: &["kanban", "trello", "columns"],
        group: Make,
        takes: Note,
        shape: Card,
        prompt: "Show this note as a `Board`, as the root of one surface in the wholeNote slot. \
The note's headings are the columns and its list items the cards. When the headings already make \
good columns, leave them as they are. When the items have no headings, lay them out in To do, \
Doing and Done by what the note says about each. Use the note's own items, word for word.",
    },
    Builtin {
        name: "timeline",
        title: "Events in order",
        hint: "A timeline of what?",
        aliases: &["history", "roadmap", "dates"],
        group: Make,
        takes: Subject,
        shape: Card,
        prompt: "Lay this out as a `Timeline`, oldest first. Each item has a short title, its \
date or time as I'd write it, and at most one sentence on what happened or will. Use the success \
tone for what's done and warning for what's at risk, and no tone for the rest. Keep the 4 to 15 \
events that matter. When a date isn't known, leave the time out rather than guess.",
    },
    Builtin {
        name: "dashboard",
        title: "The numbers at a glance",
        hint: "What should it track?",
        aliases: &["metrics", "kpi", "stats", "overview"],
        group: Make,
        takes: Subject,
        shape: Card,
        prompt: "Build a small dashboard for this as one surface: a `Grid` of two or three \
columns of `Card`s. Lead with the two to four numbers that matter most, each a large \
`Typography` heading with a caption under it that says what it is. Then add what explains them: \
a `Chart` for a comparison or a trend, a `Sparkline` beside a number that has a history, a \
`Gauge` or `Progress` for something with a target. Bind values to the data model. Use only \
numbers I gave you or that the note holds, and leave out any part you have no numbers for.",
    },
    Builtin {
        name: "slides",
        title: "A short deck to flip through",
        hint: "What's the talk about?",
        aliases: &["presentation", "deck", "present"],
        group: Make,
        takes: Subject,
        shape: Card,
        prompt: "Turn this into a short deck: one `Carousel` with 3 to 8 slides, each a `Box` \
holding a `Column`. A slide makes one point: its title, a `Typography` h3, says the point as a \
sentence, and under it come at most three short lines, or one `Chart` or `Table` when that shows \
it better. Open with the conclusion, not with a title slide or an agenda, and end on what should \
happen next.",
    },
    Builtin {
        name: "quiz",
        title: "Test me on it",
        hint: "A quiz on what?",
        aliases: &["test", "questions", "exam"],
        group: Make,
        takes: Subject,
        shape: Card,
        prompt: "Quiz me on this with one `Questionnaire`: five questions, one at a time, each \
with three or four choices, that test whether I understand it rather than recall words. Make \
every wrong choice believable, vary which place the right one is in, and don't give the answers \
away in the card. When I submit, change the same surface to show my score and, for each question \
I got wrong, the right answer and why in one sentence.",
    },
    Builtin {
        name: "flashcards",
        title: "Cards to learn it by heart",
        hint: "Flashcards for what?",
        aliases: &["learn", "study", "anki", "memorize"],
        group: Make,
        takes: Subject,
        shape: Card,
        prompt: "Make flashcards for this: one `Carousel` of 8 to 15 `Card`s. Each holds a \
question or a term as a `Typography` h4 and, under it, a closed `Collapsible` titled Answer with \
the answer in one or two sentences. One fact per card, the basics first, worded so that I have \
to think before I open it.",
    },
    Builtin {
        name: "calculator",
        title: "Work it out with my own numbers",
        hint: "What should it work out?",
        aliases: &["calc", "estimate", "compute", "convert"],
        group: Make,
        takes: Subject,
        shape: Card,
        prompt: "Build a small calculator for this with one `Canvas`. Draw two to five inputs, \
each with its name, its value and a track I can drag or click to change it, and the result large \
beside or under them. Everything recalculates in `onEvent` as I drag. Start from my numbers, or \
from sensible ones when I gave none. Round values to steps that make sense, show units, and show \
the formula in one small line so I can check it. Put it on a transparent background and use \
`size.dark` for the colours.",
    },
    Builtin {
        name: "timer",
        title: "A countdown or a pomodoro",
        hint: "How long, and for what?",
        aliases: &["countdown", "pomodoro", "stopwatch", "clock"],
        group: Make,
        takes: Words,
        shape: Card,
        prompt: "Build a timer for this with one `Canvas` about 200 points high: the time left \
in large figures, a ring or bar that empties with it, and Start, Pause and Reset buttons drawn \
in the canvas and handled in `onEvent`. When I press Start, keep the end time in state from \
Date.now(), and work out the time left from it in `onFrame`, so it stays right when I scroll \
away and back. While it's paused or done, `onFrame` returns the state unchanged. At zero, show \
clearly that it's over. For a pomodoro, go from work to break and count the rounds.",
    },
    Builtin {
        name: "game",
        title: "Something small to play",
        hint: "What kind of game?",
        aliases: &["play", "fun"],
        group: Make,
        takes: Words,
        shape: Card,
        prompt: "Build this game with one `Canvas`, 320 to 480 points high, that's fun within \
ten seconds. Draw it in `render`, move it in `onFrame` and take clicks, moves and keys in \
`onEvent`; everything works with the pointer alone, and with arrow keys or letters where that \
helps. Show the score, start on the first click with one short line on how to play, and offer \
to play again when it ends. Keep sprites and particles in the script's own variables and only a \
few numbers in state.",
    },
    Builtin {
        name: "tracker",
        title: "Keep track day by day",
        hint: "What do you want to keep track of?",
        aliases: &["habit", "habits", "log", "streak"],
        group: Make,
        takes: Subject,
        shape: Card,
        prompt: "Make a tracker for this that I can tick for a week. Use one `Card` with a \
`Typography` subtitle naming the week, then for each habit or thing a `ToggleGroup` labelled \
with it, multiple on, with the seven days as options, bound to its own path in the data model. \
For something counted rather than done, use a `NumberField` for each day's amount instead. \
Start from what the note already records.",
    },
    // ----------------------------------------------------------------------------- Plan
    Builtin {
        name: "todo",
        title: "Pull out what's left to do",
        hint: "To-dos about what?",
        aliases: &["tasks", "actions", "next", "action-items"],
        group: Plan,
        takes: Note,
        shape: Text,
        prompt: "Pull out everything that still has to be done: tasks, promises, open questions \
that need someone to act. Write them as Markdown tasks (- [ ] …), the most pressing first, each \
starting with a verb. Add who and by when only where the text says so. Leave out what's done and \
anything you'd be adding yourself. If nothing is left to do, say that in one line.",
    },
    Builtin {
        name: "plan",
        title: "Steps from here to done",
        hint: "What do you want to get done?",
        aliases: &["steps", "project", "goal", "goals"],
        group: Plan,
        takes: Subject,
        shape: Card,
        prompt: "Turn this into a plan I can work through, in one `Card`: two to five stages, \
each a `Typography` subtitle with when it happens in a caption, and under it the steps as \
`CheckBox`es bound to the data model. Work back from the deadline if there is one. Each step is \
something I can start and finish in one sitting. Put the step most likely to go wrong early. \
Only when something could stop the whole plan, add one warning `Alert` that names it.",
    },
    Builtin {
        name: "agenda",
        title: "An agenda for a meeting",
        hint: "Which meeting, and how long?",
        aliases: &["meeting", "minutes", "sync"],
        group: Plan,
        takes: Subject,
        shape: Text,
        prompt: "Write the agenda for this meeting as a numbered Markdown list. Each item says \
what has to be decided or known by the end of it, who leads it if that's known, and its minutes. \
The minutes add up to the meeting's length, 30 if I didn't say. Put the decision that matters \
most first. End with one line on what to read or bring, only if there is something.",
    },
    Builtin {
        name: "decide",
        title: "Weigh the options and pick one",
        hint: "What are you choosing between?",
        aliases: &["compare", "choose", "versus", "options"],
        group: Plan,
        takes: Subject,
        shape: Card,
        prompt: "Help me decide, in one `Card`. Compare the options in a `Table`: one row per \
option, and as columns the three to five things that would really change the choice for me. Say \
facts in the cells, not ticks or scores. Under it, one info `Alert` with your pick as its title \
and, in its text, the reason in one or two sentences and what would change your mind. If I named \
no options, take the realistic ones.",
    },
    Builtin {
        name: "proscons",
        title: "For and against",
        hint: "For and against what?",
        aliases: &["pros", "cons", "tradeoffs"],
        group: Plan,
        takes: Subject,
        shape: Card,
        prompt: "Lay out what speaks for and against this in one `Card`: a `Grid` of two \
columns, each a `Column` that starts with a `Typography` subtitle, For and Against, and holds \
three to six points as `Text`. Each point is one specific sentence about this case, the \
strongest first. Don't pad one side to match the other. End with one line on which side weighs \
more and why.",
    },
    Builtin {
        name: "budget",
        title: "What it costs, added up",
        hint: "A budget for what?",
        aliases: &["costs", "money", "expenses", "price"],
        group: Plan,
        takes: Subject,
        shape: Card,
        prompt: "Make a budget for this as one `Table`: item, what it covers and amount, grouped \
so that related rows sit together, with a Total row at the end that adds up. Take the amounts I \
gave you or that the note holds. Where you have to estimate, use a realistic figure for the \
place and time and mark the item with (est.). Use one currency, mine if you can tell. Check the \
total before you show it.",
    },
    Builtin {
        name: "trip",
        title: "A day-by-day itinerary",
        hint: "Where, when and who with?",
        aliases: &["travel", "itinerary", "holiday", "vacation"],
        group: Plan,
        takes: Subject,
        shape: Card,
        prompt: "Plan this trip as one surface of `Tabs`, a tab for each day, each holding a \
`Timeline`: real, named places in an order that keeps travel short, with a time and one line on \
why it's worth it or what to book ahead. Leave room to eat and rest. Fit it to what I said about \
dates, people, budget and taste, and to the season. Check opening days if you can look things \
up, and leave out a place you aren't sure exists.",
    },
    Builtin {
        name: "week",
        title: "What I did this week and what's next",
        hint: "Which week, or about what?",
        aliases: &["standup", "review", "weekly", "journal"],
        group: Plan,
        takes: Note,
        shape: Text,
        prompt: "Write my week in review from my notes. Look at the Markdown notes in the notes \
folder, which is your working folder, that changed in the last seven days; skip hidden folders, \
and change no files. Write three short lists under bold labels: what got done, what's still \
open, and what comes next. Name the note each point comes from in brackets. If only this note \
changed, use this one.",
    },
    // ----------------------------------------------------------------------------- Write
    Builtin {
        name: "draft",
        title: "Write a first version",
        hint: "What should it say, and to whom?",
        aliases: &["email", "letter", "post", "message", "write"],
        group: Write,
        takes: Subject,
        shape: Text,
        prompt: "Write this for me, ready to send or post. Use the form it calls for: an email \
has a subject line, a message is short, a post has a first line worth reading. Write as me, in \
plain words and the tone the note is in, and get to the point in the first sentence. Say only \
what I told you or the note says; where it needs a fact only I know, put a short question in \
[brackets] there.",
    },
    Builtin {
        name: "reply",
        title: "Answer a message",
        hint: "Paste the message, or say what to answer",
        aliases: &["respond", "answer"],
        group: Write,
        takes: Subject,
        shape: Text,
        prompt: "Write my reply to this message. Answer everything it asks, in the order that \
helps the reader, no longer than the message itself. Match how formal it is, and write in its \
language. Where the answer depends on something only I know, put a short question in [brackets] \
there rather than decide for me.",
    },
    Builtin {
        name: "continue",
        title: "Carry on writing",
        hint: "Where should it go next?",
        aliases: &["more", "next-paragraph", "autocomplete"],
        group: Write,
        takes: Note,
        shape: Text,
        prompt: "Carry on writing from there, or from where the note ends. Write the next one to \
three paragraphs, or the next items when it's a list, in the same voice, tense, language and \
formatting, so that nobody could tell where I stopped. Move it forward: don't repeat or sum up \
what's already there, and don't end with a conclusion unless it's the end.",
    },
    Builtin {
        name: "rewrite",
        title: "Say it more clearly",
        hint: "How should it read?",
        aliases: &["improve", "clarify", "edit", "rephrase"],
        group: Write,
        takes: Note,
        shape: Edit,
        prompt: "Rewrite this so it's clear on the first read: the point first, short sentences, \
plain words, no filler. Keep my voice, and keep every fact and any doubt I expressed. Leave \
sentences that already work as they are.",
    },
    Builtin {
        name: "fix",
        title: "Correct spelling and grammar",
        hint: "Anything to watch for?",
        aliases: &["grammar", "spelling", "proofread", "typos"],
        group: Write,
        takes: Note,
        shape: Edit,
        prompt: "Correct the spelling, grammar and punctuation, and nothing else. Don't change \
my wording, my style or the variety of the language I write in. Leave names, code, links and \
quotes alone. If nothing needs correcting, say so in one short line and propose no edit.",
    },
    Builtin {
        name: "shorten",
        title: "Cut it down",
        hint: "How short?",
        aliases: &["shorter", "concise", "trim", "condense"],
        group: Write,
        takes: Note,
        shape: Edit,
        prompt: "Make this about half as long. Cut repetition, throat-clearing and anything the \
reader already knows before you cut a fact. Keep every decision, name, number and date, and keep \
my voice.",
    },
    Builtin {
        name: "expand",
        title: "Add the missing detail",
        hint: "What needs more?",
        aliases: &["longer", "elaborate", "detail"],
        group: Write,
        takes: Note,
        shape: Edit,
        prompt: "Fill this out where a reader would be left asking how, why or for example. Work \
from what's here and from what's generally known; don't make up facts, numbers or events about \
me. Keep my voice and the order I wrote it in, and don't add an introduction or a conclusion.",
    },
    Builtin {
        name: "tone",
        title: "Change how it sounds",
        hint: "Friendlier? More formal? Firmer?",
        aliases: &["voice", "style", "formal", "friendly"],
        group: Write,
        takes: Words,
        shape: Edit,
        prompt: "Change the tone to the one I typed after the command. Keep what it says: the \
same facts, the same asks, about the same length. Change the words, not the message, and don't \
overdo it.",
    },
    Builtin {
        name: "translate",
        title: "Into another language",
        hint: "Into which language?",
        aliases: &["language", "translation"],
        group: Write,
        takes: Words,
        shape: Text,
        prompt: "Translate this into the language I typed after the command. Make it read as if \
it had been written in that language: translate the meaning, find the usual phrase for idioms, \
and keep the tone. Keep names, code, links, numbers and the Markdown as they are. Write only the \
translation.",
    },
    Builtin {
        name: "tidy",
        title: "Put a messy note in order",
        hint: "How should it be organised?",
        aliases: &["organize", "organise", "structure", "format", "clean"],
        group: Write,
        takes: Note,
        shape: Edit,
        prompt: "Put this in order: group what belongs together, add short headings where there \
are really separate parts, turn runs of items into lists and things to do into Markdown tasks \
(- [ ] …), and merge what's said twice. Keep my words wherever they work, and keep every fact, \
link, picture and ticked task. The first line stays the title.",
    },
    Builtin {
        name: "title",
        title: "Give the note a name",
        hint: "What should it stress?",
        aliases: &["name", "rename", "headline"],
        group: Write,
        takes: Note,
        shape: Edit,
        prompt: "Give this note a title of two to six words that I'd recognise in a list a month \
from now: specific, in sentence case, with no quotes or full stop. A note's title is its first \
line. When that line already works as a title, replace it. When it's part of the text, add the \
title as a new first line above it. Whatever else I pointed to, change only the title.",
    },
    // ----------------------------------------------------------------------------- Think
    Builtin {
        name: "summary",
        title: "The short version",
        hint: "What should it focus on?",
        aliases: &["summarize", "summarise", "tldr", "recap", "sum"],
        group: Think,
        takes: Note,
        shape: Text,
        prompt: "Sum this up for someone who hasn't read it. Start with one sentence that says \
the point, then up to five bullets with what they'd need to know: decisions, numbers, dates and \
what's still open. Leave out how it got there. When it's short already, the one sentence is \
enough.",
    },
    Builtin {
        name: "explain",
        title: "Make it easy to understand",
        hint: "What should it explain?",
        aliases: &["eli5", "what", "why", "teach"],
        group: Think,
        takes: Subject,
        shape: Text,
        prompt: "Explain this to a smart person who's new to it. Say in one or two sentences what \
it is and why it matters, then how it works, with one concrete example. Use everyday words, and \
explain a technical term the first time you need it. Stop when it's clear. If part of it is \
disputed or you aren't sure, say which.",
    },
    Builtin {
        name: "ideas",
        title: "Ten ideas to start from",
        hint: "Ideas for what?",
        aliases: &["brainstorm", "suggest", "inspiration"],
        group: Think,
        takes: Subject,
        shape: Text,
        prompt: "Give me ten ideas for this, as a numbered list: a few words in bold, then one \
sentence on how it would work here. Make them really different from each other: some I could do \
today, some bold, at least two I wouldn't have thought of. Fit them to what I told you, and \
leave out the ones everyone starts with.",
    },
    Builtin {
        name: "questions",
        title: "What's still missing",
        hint: "Questions about what?",
        aliases: &["gaps", "missing", "unknowns"],
        group: Think,
        takes: Note,
        shape: Text,
        prompt: "Read this as someone who has to act on it, and list the questions it leaves \
open: at most seven, the one that blocks the most first. Each is one question I could answer or \
send to someone, with a few words on what depends on it. Leave out what the text already answers.",
    },
    Builtin {
        name: "critique",
        title: "Find the weak spots",
        hint: "What should it look at?",
        aliases: &["feedback", "review", "challenge", "holes"],
        group: Think,
        takes: Note,
        shape: Text,
        prompt: "Tell me honestly what's weak here: wrong or unproven claims, missing steps, \
things that contradict each other, what a sceptical reader would attack. Give the three to five \
that matter most, the worst first, each with the words it's about and how you'd fix it. Say in \
one line what's strong enough to leave alone. No praise beyond that.",
    },
    Builtin {
        name: "research",
        title: "Look it up, with sources",
        hint: "What do you want to know?",
        aliases: &["search", "web", "find", "google"],
        group: Think,
        takes: Subject,
        shape: Text,
        prompt: "Find this out. Search the web if you can, read the pages rather than their \
summaries, and prefer original and recent sources. Start with the answer in one or two \
sentences, then what supports it in up to six bullets, each with a Markdown link to the page it \
comes from and its date where that matters. Say where sources disagree and what you couldn't \
find. If you can't search from here, say so in the first line and answer from what you know, \
without links.",
    },
    Builtin {
        name: "factcheck",
        title: "Check what it claims",
        hint: "Which claim?",
        aliases: &["verify", "check-facts", "true"],
        group: Think,
        takes: Note,
        shape: Text,
        prompt: "Check the facts in this. Take each claim that can be checked, the ones that \
matter most first and ten at most, and say in bold whether it's Right, Wrong or Unclear, then \
why in one sentence with a Markdown link to the source. Search the web if you can; if you can't, \
say so first and mark what you only remember as Unclear. Skip opinions and what only I could \
know.",
    },
    Builtin {
        name: "related",
        title: "Find my other notes about this",
        hint: "Notes about what?",
        aliases: &["links", "similar", "backlinks", "notes"],
        group: Think,
        takes: Note,
        shape: Text,
        prompt: "Find my other notes that have to do with this. Search the Markdown notes in the \
notes folder, which is your working folder, by the names, topics and words that matter here; \
skip hidden folders and this note, and change no files. List up to eight, closest first: the \
note's title in bold, then one line on what it says about this. If none are close, say so.",
    },
];
