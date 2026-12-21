# Share with people and agents

You decide who can read what, and the same rules apply to people, agents and plugins:

- You give access one collection at a time. Nobody sees anything you didn't give them.
- When you take access back, it stops at once: their next read is turned away.
- Activity records every read: who read what, when, and whether it was allowed or turned away.
- People you share with read from this computer, while it is on. Nothing is uploaded to a server.
- An agent passes what it reads to the AI model it uses, as it does with anything else you ask it.

## Agents

Oikome works with agents that run on this computer and speak MCP, a standard way for AI apps to reach data: Claude Code, Codex and Kimi Code. An agent can search the collections you give it, read their rows, make charts from them, and cite your notes.

### Connect an agent

1. In the sidebar, open **Agents**, click **MCP**, then **Connect MCP Client**.
2. Choose the app and click **Next**.
3. Tick the collections it may read, and click **Next: Connect**. An agent sees nothing until you choose.
4. Connect the app:
   - **Claude Code**: copy the command shown, and run it in a terminal on this computer. The command holds a key that is shown only once; if it is lost, end this agent's access and connect it again.
   - **Codex** or **Kimi Code**: click **Connect Codex** or **Connect Kimi Code**, and Oikome sets it up. To do it yourself, click **Set up manually**.
5. Start a new session in the app. The dialog says the agent is connected once it first reaches Oikome. Click **Done**.

![The MCP page with an agent connected](images/share-mcp.png)

Then ask it about your data. With **brand-deals** and **tiktok-analytics**, for example:

- "Which brand deals paid the most per video, and what should I quote the next brand?"
- "Which season brought the most new followers, and which videos did it?"
- "Make a chart of revenue by source."

A chart the agent makes is saved in the collection, marked as its work.

### Help it find things in your notes

An agent finds more in notes, text files and PDFs when the collection has an index, which splits them into passages it can search and cite.

1. Open the collection and switch the view to **Index**.
2. Click **Build Index**. The first time, the dialog asks for an official DuckDB extension of about 60 MB: click **Install Extension**.
3. Under **Purpose**, choose one:
   - **Full-Text Search** finds passages by their words.
   - **Full-Text and Semantic Search** also finds passages by their meaning, even when they use other words. It needs a model of about 1.2 GB, which is downloaded once and runs on this computer.
4. Click **Build Index**.

The Index view then shows each file and its passages. Use **Retrieval Test** to search them the way an agent would. Building an index changes nothing in your files, and nothing in Oikome's own search.

### Give it your skills

A skill is a folder with a SKILL.md file: instructions for a task, and any files they need. Agents that support skills, such as Claude Code, Codex and Kimi Code, use one when its task comes up.

1. In the sidebar, open **Agents**, click **Skills**, then **Add Skill**.
2. Choose **New Skill**, enter a **Name** and a **Description** that says when an agent should use it, and click **Create Skill**. To add a skill you already have, choose **Upload** and pick its folder or ZIP.
3. Click **Edit SKILL.md**, write the instructions and click **Save**.

A skill that is turned on is offered to every agent you connected, and the agent can install it where it keeps its skills. Click **Share…** to let contacts see it and get a copy; a copy they got stays with them. Skills your contacts share with you are under **From Contacts**. Oikome never runs a skill's scripts.

### Change or end its access

The MCP page lists each agent, what it reads and when it was last used. Below it, a switch for each collection changes what the agent may read, at once.

To end an agent's access, click **Edit**, then **End Access**, and confirm. Its key stops working at once. Its past reads stay in Activity.

Agents connect only on this computer. They can't read collections that other people share with you.

## People

Sharing is between people who each run Oikome. Each person has an ID, and you share with the people you add as contacts.

### Add a contact

Your ID is in **Settings**, under **Data Center Details**, and in the **Add Contact** dialog, with a button to copy it. Give it to people who want to share with you.

To add someone:

1. In the sidebar, click **Sharing**, then **Add Contact**.
2. Choose **By ID**, and enter their **Name** and **Their ID**.
3. Click **Add**.

The names you give contacts are kept only on this computer; they never see them.

### Share a collection

1. Open the collection and click **Share…**.
2. Under **With**, choose the contact.
3. Under **Access**, **Can view live** lets them read it from this computer while it is on. Nothing is copied to them.
4. Under **Ends**, choose **In 7 days**, **In 30 days** or **In a year**.
5. Click **Share**.
6. Oikome shows an invite code. Send it to them any way you like, such as a message or an email. It is shown only once, and only their data center can use it.

![Sharing a collection](images/share-dialog.png)

On their side, they click **Sharing**, then **Add Contact**, choose **From an invite**, paste the code and click **Add Invite**, then **Accept**. The collection appears in their Collections, under **Shared With You**.

**Can keep a copy** gives them a copy that stays up to date and stays with them if you stop sharing. It isn't offered for folders viewed where they are, such as the examples.

### When they are on another network

The first time someone outside your home or office network needs to reach this computer, Oikome asks: "Let people reach this computer from outside your network?" Click **Allow** to let Oikome open a port on your router. Anyone on the internet can then find that port, but only the people you share with can read through it, and every attempt shows in Activity. Click **Deny** to share only with people on your network.

To change this later, go to **Settings**, then **Network**. If the port can't be opened, turn on UPnP in your router's settings, or use a VPN such as Tailscale.

### Stop sharing

In **Sharing**, the table **Shared by You** lists every share: the collection, the person, what they get and until when. Click **Stop** on a row. They are turned away from their next read.

## Activity

Click **Activity** in the sidebar to see every time someone or something read your data. Each line shows when, who, what, how (a share, an agent, a plugin, or this computer), and whether it was allowed or turned away.

![Activity](images/share-activity.png)

- The buttons at the top keep only **People**, **Agents**, **Plugins** or **You**. **Everyone** shows them all.
- Click a line for more about it, and a button to the page where you can change it, such as MCP or Sharing.

Activity is kept only on this computer, for 90 days. Home shows the latest lines under **Recent Activity**, and how many reads others made in the last 7 days.

## Next

To start with your own folders, go to **Collections** and click **Add Files**. Remove the examples once you have your own collections, or keep them to come back to. The [Welcome](1%20Welcome.md) page links to every part of this guide.
