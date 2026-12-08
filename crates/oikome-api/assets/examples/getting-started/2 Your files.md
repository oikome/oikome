# Your files

Oikome works with the folders you already have. Add one, and you can search, open, chart and share its files, while the files stay where they were.

## What a collection is

A collection is a set of things you keep together: a folder of photos, your notes, a year of bank statements. Most collections are a folder on your computer that Oikome reads in place, without copying it. Oikome marks these **Viewed where it is**, as it does all four examples.

Click **Collections** in the sidebar to see them all. Each one is shown as a cover with a preview: a few photos, the first lines of a note, or the first rows of a table. The line under its name says where it is kept, what it holds and who can see it, for example "Local · 15 photos · Only you".

![The Collections page](images/files-collections.png)

The toolbar above the covers changes what you see:

- **All**, **Photos**, **Notes**, **Tables** and **Folders** show every collection, or only one kind.
- The sort button orders them by **Name**, **Last Changed**, **Size** or **Kind**. The newest changes come first until you choose otherwise. Choose the same order again to reverse it.
- The two buttons beside it switch between covers and a list.

Your choices are kept in this browser. Collections that other people share with you are listed separately, under **Shared With You**.

## Add your own folder

Adding a folder doesn't copy or change its files.

1. In **Collections**, click **Add Files**.
2. Under **Add To**, choose **New Collection**.
3. Under **How to Add**, keep **Keep in Place**.
4. **What to Add** is now **A whole folder**: a new collection starts from a folder.
5. Click **Choose Folder…**. Click folders to open them, use **Up one folder** to go back, and click **Choose This Folder** when you are in the folder you want.
6. Oikome suggests a name for the new collection from the folder's name. Change it if you like.
7. Click **Add Files**.

![Adding a folder from this computer](images/files-add-folder.png)

The new collection opens at once.

- Oikome looks at the folder again about every minute, so files you add, change or delete with other apps show up on their own. To see changes right away, open the collection and click **Read Again**.
- If the folder is on a drive that is disconnected, the collection shows that it can't be reached. Names, text and small pictures still show, and the files open again once the drive is back.
- Hidden folders can't be added.

## Add more files to a collection

Open the collection, click **Add Files**, choose how to add them, and click **Choose Files…**. Files are added to the folder you are in.

- **Keep in Place** adds files where they are, without copying them.
- **Copy to Oikome** keeps a copy in Oikome, so the original can be moved or deleted. Copies go to the Imports folder of your data folder. Up to 32 MB can be copied at a time, and existing files are never replaced.

To add a whole folder to a collection you already have, use **Add Files** in **Collections**, and choose the collection under **Add To**.

You can also start from an empty collection. In **Collections**, click **New Collection**, enter a **Name**, and click **Create**. The name may use letters, numbers, - and _, must start with a letter, and can't be changed later. Then click **Add Files** in the new collection.

## Bring in data from other apps

Some data lives in other apps. A source brings it into a collection and keeps it up to date. Click **Sources** in the sidebar, then **Add Source**, choose one of these, and click **Continue**:

- **File Import** adds folders and files from this computer, as described above.
- **Notion** brings in pages and databases from your Notion workspace.
- **RustFS** reads files from object storage.

To connect Notion:

1. Click **Notion**, then **Allow** when Oikome asks whether Notion may connect to its sites. The plugin can reach only api.notion.com and Notion's file storage.
2. Follow the three steps in the dialog: create an internal connection in Notion, add it to the pages you want to bring in, and paste its token. The token is kept in this computer's system keychain.
3. Click **Find Pages and Databases**, and tick the ones to bring in.
4. Under **Destination**, choose a new collection or a subfolder of an existing one, and click **Add Notion Source**.

Notion is read once an hour. The pages come in as files that you can open and search, but not edit, because the next sync would replace your changes.

The Sources page lists every source with its status and when it was last and will next be read. Use the sync button on a row to read it now, or its **More actions** menu to **Pause**, **Resume** or **Remove Source…**. Removing a source keeps the collection and everything already in it.

## Where your files are kept

Oikome keeps its own data in your data folder: the Oikome folder in your home folder (`~/Oikome` on a Mac, `C:\Users\<you>\Oikome` on Windows). **Settings** shows its exact place, under **Data Center Details**. Inside it, the Examples folder holds the examples, and the Imports folder holds the copies made with Copy to Oikome. Folders viewed where they are stay exactly where they were.

New collections are kept on this computer, which Oikome calls **Local**. You can also keep them on a NAS, a cloud drive, object storage, or another folder or disk. Add the place in **Settings**, under **Storage**, with **Add Storage**, and choose **Use for New Collections** if new collections should go there. The places you have added are listed in the sidebar under **Places**.

## Remove a collection

1. Open the collection and click **More actions** (the ⋯ button).
2. Choose **Remove Collection**, and then **Remove**.

Sharing it stops at once. Its files are not deleted: a folder viewed where it is stays exactly as it was. A removed example is not added again.

## Back up

Your data folder is on this computer only, so turn on backups.

1. Go to **Settings**. In the **Backup** card, click **Turn On…**.
2. Under **Place**, choose where backups go, and click **Choose…** to pick a folder. A folder on another disk, a NAS or a drive's sync folder is safer than this computer's own disk.
3. Click **Add Another Place** to keep backups in up to four places.
4. Under **When**, choose **Daily** or **Weekly**, and the time.
5. Click **Turn On**.

![Turning on backups](images/files-backup.png)

Nothing is backed up until the time you chose, or until you click **Back Up Now**. A time missed while Oikome isn't running is made up when it runs again. Oikome keeps one backup a day for a week, one a week for a month, and one a month for a year. Click **Check Backup** now and then to make sure the backups can be read.

Backups hold your data folder, encrypted with a key that comes from your recovery key. They don't hold the original files of folders viewed where they are, or your passwords and sign-ins. Back up those folders the way you already do, for example with Time Machine.

To restore, click **Restore from Backup…**, choose the backup, and click **Restore**. Then quit Oikome and start it again. A backup can be restored only to the data folder it was made from, on this computer.

Keep your recovery key somewhere safe too, such as a password manager or a USB drive. To see it again, go to **Settings**, then **Recovery Key**, and click **Show Again**.

## Next

[Notes and files](3%20Notes%20and%20files.md): open every kind of file, edit notes, link them, and search.
