# Welcome to Oikome

Oikome brings the files on your computer together in one place, where you can search them, chart them, ask an agent about them and share them. Your notes, photos and spreadsheets stay where they are, as ordinary files. Nothing leaves this computer unless you share it with someone or connect an agent to it.

The quick start below takes about ten minutes and uses the examples that are already here.

![Home, the first page you see](images/welcome-home.png)

## The examples

The examples follow a fictional travel creator through one year of filming Xinjiang, in western China, across all four seasons, and posting the videos on TikTok. They are four collections:

| Collection | What it holds |
| --- | --- |
| getting-started | This guide. |
| brand-deals | Every brand deal in a spreadsheet, plus a media kit PDF, a logo, a checklist and two briefs, linked to each other. |
| tiktok-analytics | A year of TikTok numbers, exported as four CSV files, with tables and charts already made. |
| photo-library | Photos: two new ones at the top, the rest in the folders Landscape, Portrait and Inspiration. |

Each one is an ordinary folder in the Examples folder of your data folder. Change them with any app, and remove them once you have your own collections. [Your files](2%20Your%20files.md) explains how.

## Quick start

### 1. Turn your data files into charts

Exports and spreadsheets become charts you can click into. Here, the creator wants to know which months earned the most, and where the money came from.

1. In the sidebar, click **Collections**, then open **tiktok-analytics**.
2. At the top of the collection, switch the view from **Files** to **Analysis**.
3. Under **Analysis tables**, choose **revenue**. Its saved charts are the tabs above the chart. Choose **Revenue by month**.
4. Click the tallest bar, November 2026, and choose **Drill Down to 2026-11**. The chart now shows that month day by day. Click **All** in the drill path above the chart to go back.
5. Choose the **Revenue by source** tab. Brand deals brought in half of the year's money, more than the shop, Creator Rewards and LIVE gifts together.

![Revenue by month in tiktok-analytics](images/welcome-revenue.png)

You didn't have to set anything up: the four CSV files became tables when the examples were added, and each table is rebuilt whenever its file changes. Excel files work the same way. Open **brand-deals**, choose **Analysis**, and the table **brand_deals**, made from Brand deals.xlsx, already has a chart of fees by brand.

Two of the charts, Followers and Revenue by month, are on Home. **Publish to Home** puts any other chart there too.

### 2. Ask an agent about your files

Give an agent, such as Claude Code, Codex or Kimi Code, the collections you choose, and ask it questions in plain words. It reads only the collections you give it.

1. Open **brand-deals**, switch the view to **Index**, and click **Build Index**. Keep **Full-Text Search**. The first time, the dialog asks for an official DuckDB extension of about 60 MB: click **Install Extension**. Then click **Build Index**. The agent can now search the notes and the media kit, and quote them.
2. In the sidebar, open **Agents**, click **MCP**, then **Connect MCP Client**.
3. Choose your app, for example **Claude Code**, and click **Next**.
4. Tick **brand-deals** and **tiktok-analytics**, and click **Next: Connect**.
5. For Claude Code, copy the command shown and run it in a terminal. For Codex or Kimi Code, click **Connect Codex** or **Connect Kimi Code**.
6. Start a new session in the app and ask: "Which brand deals paid the most per video, and what should I quote the next brand?"

![Choosing what an agent can read](images/welcome-mcp.png)

The agent answers from the deals, the rates in the checklist and the revenue rows. Each read shows up in **Activity**, and you can take its access back at any time on the MCP page.

### 3. Open any file without copying it

Oikome opens your files where they are, without importing or converting them.

1. Open **brand-deals**. Its folder, Briefs, comes first, then its files.
2. Click **Deal checklist.md**. The note opens formatted, with its tags at the bottom.
3. In the note, click the link **media kit**. The PDF opens in the same viewer. Use your browser's Back button to return to the note, then click **logo** to see the SVG file.
4. Close the viewer, open **photo-library**, and click a photo. Click it again to fill the screen, and scroll to zoom in. The ← and → keys move through the folder.

All of these files are in the Examples folder. Change Deal checklist.md in any text editor, and Oikome shows the change within a minute.

### 4. Search every collection at once

Press ⌘K (Ctrl+K on Windows and Linux), or click **Search everything** in the sidebar, and type `Kanas`. The winter brief, the photo of Kanas Lake and the videos filmed there come up together: notes, photos and the rows of tables, from every collection.

![Searching for Kanas](images/welcome-search.png)

### 5. Share with people you choose

To share a collection with someone who also uses Oikome, open it and click **Share…**. They read it from this computer for as long as you choose, and you can stop sharing at any time. [Share with people and agents](5%20Share%20with%20people%20and%20agents.md) explains how.

## Next

- [Your files](2%20Your%20files.md): bring in your own folders and files, see where everything is kept, and back it up.
- [Notes and files](3%20Notes%20and%20files.md): the viewer, editing notes, links, tags and search.
- [Tables and charts](4%20Tables%20and%20charts.md): make tables and charts from your files, and arrange Home.
- [Share with people and agents](5%20Share%20with%20people%20and%20agents.md): share with contacts and agents, and see every read in Activity.

Oikome is available in nine languages. To change the language or the style, go to **Settings**, then **Appearance**.
