# Tables and charts

Oikome turns the data files in a collection into tables you can chart, filter and compare, without changing the files. Choose what to compare and how to total it, and the chart updates as you go.

## Turn files into tables

CSV, TSV, Parquet, JSON and JSON Lines files can become analysis tables, and so can spreadsheets: Excel (xlsx, xls, xlsm, xlsb) and OpenDocument (ods). Each table is rebuilt whenever its files change, so the charts made from it stay up to date.

1. Open a collection and switch the view to **Analysis**.
2. Click **Create Analysis Tables…**.
3. Tick the files to analyse. **Select all** ticks every one. A spreadsheet lists each sheet; ticking the spreadsheet ticks all of them.
4. Click **Create**.

Each table is named after its file: `revenue.csv` becomes the table `revenue`, shown as `tiktok-analytics.revenue`. The files of one kind in a subfolder become one table, named after the folder. A spreadsheet with several sheets becomes one table per sheet, named after the file and the sheet.

The examples already have their tables. In **tiktok-analytics**, the four CSV files are the tables daily, revenue, shop and videos. In **brand-deals**, Brand deals.xlsx is the table brand_deals.

When a collection has several tables, choose one under **Analysis tables**. The line under its name says what it was made from, how many rows it has and when it was last updated. To stop analysing a file, click **Remove Analysis Table…**. The file itself stays.

### Column types

Below the chart, **Columns** lists each column with the type Oikome read it as, such as **String** (text), **Integer**, **Double** (a number with decimals), **Date** or **Timestamp**. If a column was read the wrong way, for example postal codes read as numbers, choose another type in its menu. Only types that make sense are offered, and the file is not changed. Choose **Decimal** for amounts of money, so that sums come out exact.

## Make a chart

The creator wants to know which season kept people watching longest. Follow these steps in **tiktok-analytics** to find out.

1. Switch the view to **Analysis**, and choose **videos** under **Analysis tables**.
2. Click **New Chart**. A new tab, **Untitled**, appears with the label **Not Saved**. The new chart is a column chart of how many videos were posted each month: **posted_at (Month)** on the X-Axis, and **COUNT(\*)**, the number of rows, under **Metrics**. The settings are in the panel beside the chart, and every change shows at once.
3. Under **Dimensions**, click the **×** next to **posted_at (Month)** to remove it. Then click **Add to X-Axis** and choose **season**.
4. Under **Metrics**, click **Add Metric**. In the dialog, choose **AVG · Average** as the **Aggregate Function** and **avg_watch_sec** as the **Column**, then click **Add**.
5. Click the **×** next to **COUNT(\*)** to remove it, so that only the average is left.
6. Click **Save…**, name the chart "Watch time by season", and click **Save**. **Save and Publish** saves it and puts it on Home too.

![A new chart of watch time by season](images/charts-new-chart.png)

Winter and autumn videos were watched a little longer than summer ones, and spring videos the least. The saved chart joins the row of tabs above it. When you change a saved chart, it is marked **Edited**: click **Save** to keep the change, or **Discard Changes**.

### Chart types

| Chart type | Good for |
| --- | --- |
| Table | Rows and totals, with a column for each value of a dimension. |
| Column Chart | Comparing amounts, or showing them over time. |
| Bar Chart | Ranking things with long names, such as video titles. |
| Line Chart | A trend over time, such as followers. |
| Area Chart | A trend over time, with its size. |
| Pie Chart | Shares of a whole, such as revenue by source. |
| Treemap | Shares of a whole with many parts, such as views by place. |
| Funnel Chart | Steps that lose people along the way, such as impressions, clicks and orders. |

The dimensions are named after where they appear: **X-Axis** and **Color** for column, line and area charts, **Y-Axis** and **Color** for bar charts, **Rows** and **Columns** for tables, **Slices** for pies, **Tiles** for treemaps and **Stages** for funnels. Color splits each bar or line by the values of another column.

### Time

When you add a date column, it becomes the chart's time, by month. Click its chip, such as **posted_at (Month)**, to choose **Year**, **Quarter**, **Month**, **Week** or **Day**.

### Filters

The **Filters** bar above the chart keeps only the rows you want.

- Click the time pill, such as **date: All Time**, to choose a range: **Last 30 Days**, **This Year**, **Last Quarter**, **Custom Range** and more. Tick **Count from the latest date in the data** to count back from the last row rather than from today, which suits data that ends in the past, like the examples.
- Click **Add Filter** and choose a column. For text, choose values or a condition such as **Contains**. For numbers, choose a condition such as **>** or **Between**.
- Under **Metric Totals**, a filter keeps only the groups whose total is in a range, such as places with more than a million views.

### Order and row limit

Under **Order**, click **Add Sort** to sort by a dimension or a metric, ascending or descending. **Row Limit** keeps the first 10, 20, 50, 100 or 1000 rows (the default), all of them, or a number you choose with **Custom**. The example chart Top 10 videos is a bar chart of views by title, sorted by views and limited to 10 rows.

### Percentages, running totals and comparisons

Click a metric's chip to change how its values are shown.

- **Summarize By** changes the calculation: sum, average, median, smallest, largest, count or distinct count.
- **Show Value As** shows each value as a **% of Total**, a **Running Total**, a **Moving Average** or a **Rank**.
- **Comparison** compares each period with an earlier one, when the chart has a time by day, week, month, quarter or year. By month, for example, choose **Month over Month** or **Same Month Last Year**. Then choose under **Data Settings** whether to show the earlier **Value**, the **Difference**, or the **% Difference**.

To go back to plain values, choose **None** under **Show Value As**.

To try it, open the chart **Monthly views** in the daily table. It compares each month with the one before.

### Drill down

Click a bar, a point or a row to look inside it. **Drill Down to 2026-06**, for example, shows June 2026 day by day, and **Drill Down by** splits it by another column. The drill path above the chart, such as **All › 2026-06**, takes you back up.

### Rename, copy or remove a chart

Click the tab of the chart you are on. The menu offers **Rename…**, **Save as New Chart…** and **Remove Chart…**. Removing a chart leaves the table and its files as they are.

**Show SQL** shows the query behind the chart, if you want to run it elsewhere.

## Put charts on Home

Click **Publish to Home** at the top of a saved chart. A card with the chart appears on Home, and its numbers are worked out again from the table whenever you open Home, so it is always current.

- The button then reads **Published**. Its menu offers **View Home** and **Remove from Home**.
- If you change the chart after publishing it, Home keeps the version you published until you click **Republish**.
- On Home, the card's menu offers **Edit Chart**, which opens it in Analysis, and **Remove from Home**.

## Arrange Home

Home shows what is new, what you have published and what is happening in your data center. To change it:

1. Click **Arrange** at the top of Home.
2. Drag a card to move it. To make it wider or narrower, drag its corner.
3. Click the minus button on a card to take it off Home. Nothing is deleted.
4. Click **Add a Card** to add one: cards from Oikome, such as **Recently added**, **A photo**, **Recent activity** and **Places**, cards from your plugins, and any saved chart.
5. Click **Done**.

![Adding a card to Home](images/charts-arrange.png)

Home looks the same in every browser you use.

### Cards from plugins

Plugins add more cards. **Photo memories**, for example, shows a photo taken around this day in an earlier year.

1. Click **Arrange**, then **Add a Card**, and click **Add** next to **Photo memories**.
2. Tick the collections it may read, such as **photo-library**, and click **Add**.

A plugin card can read only the collections you tick, at most 1,000 rows of each, and it has no internet access. Every read shows up in Activity. To see more plugins, or change what one may read, click **Plugins** in the sidebar.

## Next

[Share with people and agents](5%20Share%20with%20people%20and%20agents.md): give contacts and agents the collections you choose, and see every read.
