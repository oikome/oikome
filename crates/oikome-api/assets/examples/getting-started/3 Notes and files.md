# Notes and files

Notes, tables, photos, PDFs, audio and video open in Oikome itself, without another app. Notes can also be edited, linked to each other and tagged, and one search covers every collection.

## Inside a collection

Open a collection from **Collections**. At the top are its name and a few facts: what it holds, where it comes from, where it is stored and who can see it. Click the folder path next to **Comes from** to show the folder on your computer.

The buttons in the header:

- **Search in here** searches this collection only.
- **Share…** shares it with a contact. See [Share with people and agents](5%20Share%20with%20people%20and%20agents.md).
- **Add Files** adds files to the folder you are in. See [Your files](2%20Your%20files.md).
- **Read Again** reads the folder again now, instead of waiting up to a minute.

Below them, the view switch shows **Files**, **Index** and **Analysis**. Files lists what the collection holds. Index prepares it for agents, and Analysis turns its data files into tables and charts.

![brand-deals, viewed where it is](images/notes-collection.png)

Folders come first, then files, sorted by name. Click a folder to open it; the path at the top of the page takes you back. As on the Collections page, you can change the order and switch between covers and a list.

## Open a file

Click any file to open it in the viewer. The top line shows the file's name, its date, where it is kept and who can see it.

- **Previous** and **Next**, or the ← and → keys, move through the files in the folder.
- **Info** shows the details: the folder it is in, its kind, size, when it changed and where it came from.
- **Open in Default App** opens it in the app your computer uses for that kind of file.
- **Close**, or Esc, closes the viewer.

Each kind of file opens in its own way:

| Kind | What you see |
| --- | --- |
| Notes (Markdown) | The note formatted, with **Read** and **Source** to switch between the formatted note and its text. |
| Text and code files | The text, with line numbers. |
| Tables (CSV, TSV, Parquet, JSON) | The rows in a grid, 100 at a time, with **Previous** and **Next**. |
| Photos (JPEG, PNG, GIF, WebP) | The photo. Click it to fill the screen, zoom with a pinch or the mouse wheel, and drag to move around. |
| SVG pictures | The picture, shown safely: scripts and outside resources are removed. |
| PDF | The pages, with page buttons and zoom. |
| Audio and video | A player. |
| Anything else, such as Excel or Word | Its kind and size, and a button to show it in Finder. Use **Open in Default App** to open it. |

To try it, open **brand-deals** and click **Media kit 2026.pdf**, then **Logo.svg**. Brand deals.xlsx shows only its details here; its rows are in Analysis, as [Tables and charts](4%20Tables%20and%20charts.md) explains.

### Titles and dates for photos

A photo is named after its file unless you give it a title. To add titles, places and dates, put a file named `captions.csv` in the same folder as the photos, with these columns:

| Column | What it holds |
| --- | --- |
| file | The photo's file name. Required. |
| title | Its title, used in search and in the viewer. |
| place | Where it was taken. |
| taken | When it was taken, as `2026-09-12` or `2026-09-12 10:20`. |
| credit | Who took it. |

Every folder of **photo-library** has one. Open its `captions.csv` to see how it is written.

## Edit a note

Notes are Markdown files: plain text, with a few signs for formatting. A line that starts with `#` is a heading, a line that starts with `-` is a list item, and `**bold**` is bold. Any text editor can write them, and Oikome shows them formatted.

To change a note in Oikome:

1. Open the note and click **Edit**.
2. Change the text.
3. Click **Save Original** to change the file, or **Save a Copy** to keep the original and save your changes as a new file. ⌘S (Ctrl+S on Windows and Linux) saves the original.

The first time you save an original, Oikome asks whether to change the file. Click **Change Original**. Tick **Don't ask again for this save** if you don't want to be asked again. You can turn the question back on in **Settings**, under **File Editing Confirmations**.

![Editing a note](images/notes-edit.png)

If another app changes the file while you are editing it, Oikome tells you and doesn't save over it. Click **Reload File** to start again from the new version.

A few limits: Oikome edits text files up to 512 KB in folders on this computer. Notes in a NAS or cloud drive, and pages that come from Notion, can be read but not edited.

To write a new note, create a Markdown file (ending in `.md`) with any text editor, in the collection's folder. Oikome finds it within a minute.

## Link notes and files

A link in a note can open another file in the same collection. Write the link as you would on a web page, with the path to the file from the note's folder. Write a space in a file name as `%20`.

```md
Every deal so far is in [Brand deals.xlsx](Brand%20deals.xlsx).
- [Ski resort](Briefs/Ski%20resort.md): two videos in January.
Checked against the [deal checklist](../Deal%20checklist.md).
```

The first link opens a file in the same folder, the second a file in the Briefs folder, and the third goes up one folder. Clicking a link opens the file in the same viewer, and your browser's Back button returns to the note. A link to a heading, such as `[My rates](#my-rates)`, scrolls to it, and a link to a web page opens it in a new tab.

A link can't leave the collection. If it points outside, or to a file that doesn't exist, Oikome says so instead of opening it.

A picture is written like a link with `!` in front, and shows in the note. This guide shows its screenshots that way, with lines such as `![Editing a note](images/notes-edit.png)`. As with links, only pictures in the same collection are shown. A picture on the web isn't loaded; the note shows its text instead.

To try it, open **Deal checklist.md** in **brand-deals** and follow its links to the spreadsheet, the media kit, the logo and the briefs.

## Tags

A tag is a word that starts with `#`, such as `#winter`. A line that holds only tags, usually the last line of a note, is shown as tags under the note instead of as text:

```md
#brand-deals #brief #winter
```

A `#` followed by a space starts a heading, not a tag.

## Dates

A note's date is when its file last changed, unless the note gives its own. To give a note a date, start it with a block like this:

```md
---
date: 2026-11-25
---
```

`written:` and `created:` work too, and a time can follow the date, as in `2026-11-25 09:40`. The block isn't shown in the note. The notes of **brand-deals** all start with one.

## Search

Search looks through every collection at once: the text of notes, the titles and places of photos, file names, and the rows of tables. To search:

1. Press ⌘K (Ctrl+K on Windows and Linux), or click **Search everything** in the sidebar.
2. Type what you are looking for. Every word must appear, and accents don't matter: `musee` finds "Musée".
3. Results are grouped into **Notes**, **Photos** and **Rows**. Use ↑ and ↓ to choose one, and Enter to open it.

Search also finds collections, contacts and pages of Oikome, and offers actions such as **New Collection**, so you can go anywhere from the keyboard.

To search one collection, open it and click **Search in here**.

Collections that other people share with you are not searched.

## Next

[Tables and charts](4%20Tables%20and%20charts.md): turn data files into tables, make charts, and put them on Home.
