# Usage and configuration

[中文](configuration.md)

For installation and an overview of functions, see the [README](../README.en.md). The default values and ranges of all environment variables are in [Environment variables and configuration contract](contracts/env.md) (in Chinese).

## Signing in and checking in

### Several accounts and brands

"My accounts" (**Settings → My accounts**, also in the top right corner of the web version) lists the car brand accounts with their cars, your own account, and the household members. Click "Add account" and sign in to NIO, ONVO or Firefly in the window that opens. Each of the three brands needs its own sign-in, even for the same person, and the phone number can be the same. You can add the accounts of family members too.

- The cars of all accounts are in one list, and each car is read with the sign-in of its own account. A car that two accounts can see is only recorded once and read by an account whose sign-in works. If one sign-in expires, the other account goes on reading. When a car is transferred to another account that is signed in, its earlier records continue.
- The switches for automatic check-in, collecting rewards and opening mystery boxes are separate for each account. They are all off for a newly added account and stored in `profiles/<account>/account.env`. All other settings belong to you and don't change with the account. The Docker version stores them in `/data/settings.env`, and the Mac app in `config.env` in the app data folder.
- If you no longer want to read from an account, use "Unlink" under "My accounts". This deletes the saved sign-in and stops reading the vehicle status and checking in, while the cars and their earlier records stay available. Signing in to the same account again continues the original records. After unlinking you can also choose "Remove from list". The cars and records are then no longer shown, but not deleted. Automatic backups still contain the sign-in saved before unlinking.
- Only NIO accounts have the pages "Points check-in" and "Stock alerts". Once you are signed in to NIO they are always shown, even while you are viewing an ONVO car. "Automatic tasks" is there for all three brands: the daily card of ONVO and collecting its rewards have two switches of their own, the daily check-in and the season tasks of Firefly have two as well, and the NIO switches for checking in, collecting rewards and opening mystery boxes have no effect on them.
- When a sign-in has expired, click "Sign in again" at that account. The page states which account it is. If you enter the phone number of a different account, nothing is saved and no extra account is added. To add another account, use "Add account".
- Each device remembers which car it shows. In the web version, a device where no car has been chosen shows the car chosen most recently.

### Owner account

The Docker version has its own account. It only exists on your own device and has nothing to do with your NIO, ONVO or Firefly accounts. The car brand accounts are only used to read data.

- **Creating it**: after a new deployment, create it when you first open the local network address or `http://localhost:17861`. Enter a name and a password (at least 8 characters). Signing in only asks for the password, and it is also the "Access password" for connecting phones and the Mac app. The account can't be created when the page is opened through a domain, a public address or a reverse proxy, so that nobody else can claim it.
- **If you set `NIO_WEB_PASSWORD` before**: it automatically becomes the password of the account, and devices that are signed in don't have to sign in again.
- **If you never set a password**: open `http://localhost:17861` on the machine it is deployed on, and use it as before. Opening it through a reverse proxy doesn't count. A reverse proxy that adds no headers (`X-Forwarded-*`, `Via` and so on) can't be recognized, so create the account before you use a reverse proxy. To connect other devices, click My accounts → Set a dashboard password on that machine, or set `NIO_WEB_PASSWORD` and create the container again.
- **Changing the name or password**: **Settings → My accounts**, "NIO Mate account" at the top. After a change of password, your other devices have to sign in again. Household members are not affected.
- **If you forgot the password**: change `NIO_WEB_PASSWORD` to a value different from the previous one and create the container again. The password is then changed to it. It has no effect if the value stays the same, so an ordinary restart doesn't change a password set on the page.
- **If you no longer need a password**: stop the container, delete `owner.json` in the data folder, remove `NIO_WEB_PASSWORD` and start it again. After that it can only be opened on the machine itself.

The Mac app is only used on your own machine and doesn't have this account.

### Household members and permissions

Under "Household members" at the bottom of **Settings → My accounts**, you can give family and friends their own passwords (in v2.10.0 under Settings → Household members, and called "visitors" in v2.9.1 and earlier). The sign-in page only asks for a password, and the page is shown with the permissions of the person whose password was used.

| Permission | What it allows |
|---|---|
| Status only | Battery level, range, doors and windows, tyre pressure and software version. No position, trips or costs |
| View everything | Also position, trips, charging, swaps and costs, without changing anything |
| Operate | Also refreshing, checking in, and changing trip categories, geofences, costs and the parking spot |
| Administrator | Sees all cars, manages accounts, household members and global settings, and exports the backup of a single car. Only the owner of the dashboard can use automatic backup |

- Cars are ticked one by one. Points, rewards and orders that don't belong to a car are ticked by account. New cars and accounts are only visible to them after you tick them.
- Changes of permissions apply right away. When you change a password or delete a member, their devices are signed out at once.
- Notifications follow the permissions too: members only receive those of cars they can see, and arrivals, departures and the monthly report need "View everything". Only administrators are notified of an expired sign-in and app updates.
- A Mac or Android app connected with the password of a household member has the same permissions as that member.
- What this can't control: anyone who can open files on the server can read all data, and the content in webhooks, Telegram and Home Assistant is the same for everyone who sees it.

### How long a sign-in lasts

The sign-in details are stored encrypted with a random local key in the app data folder (only the current user can read the key file). They don't depend on the system Keychain, so repackaging or restarting the app doesn't bring up a Keychain authorization window. Unlinking only deletes the local authorization of that account. Its records stay available, and other accounts are not affected.

NIO offers no API to extend a sign-in, so you have to sign in again once it expires. The app checks with NIO every 6 hours, and you only need to sign in again if NIO refuses. The expiry time on the page may only be the lifetime of the cookie of the official website (7 days), and the sign-in doesn't necessarily expire on that day. You can also click "Check sign-in and cars", which reads the cars of that account again too, so use it when a new car is missing: in the Mac app under Settings → My accounts, and in the web version under "My accounts" in the top right corner. When the sign-in has expired, the dashboard says so, and the macOS version also shows a system notification. If a push address is configured, it is pushed as well.

### Daily points check-in

After a new installation, the Mac app has the daily points check-in of the NIO app turned on by default, and the Docker version only reads the status by default. Both can be switched under Rewards → Points check-in. The check-in runs at 09:00 Beijing time. The Mac app keeps running while it is in the menu bar. If you quit it and open it again later that day, it catches up. With automatic check-in off, only the status is read every day, and you can still check in by hand. If `NIO_CHECKIN_AUTO` is missing in an old configuration, only the status is read by default.

The dashboard reads the status of the day first and only submits a check-in if it is clearly not done yet. After submitting, the result confirmed by the server counts, and several cars of the same account share the check-in record. If NIO answers but the check-in does not work, it is tried again after 5, 10 and 20 minutes, with at most 4 automatic attempts a day. If NIO can't be reached, that doesn't count as an attempt: it is tried again every 30 minutes until the day ends, and the result is read first so that nothing is submitted twice. Checking in by hand without success doesn't count either, and the automatic check-in runs as usual.

After a check-in, NIO hands out the daily card by itself, and you don't lose it by not confirming it in the NIO app. Once the check-in is confirmed, two more things are done: cards the check-in page shows as not delivered are collected, also those of earlier days, and today's card is marked as seen so that the NIO app doesn't show it again (whether the pop-up really stays away has not been confirmed with a real account yet). If you open the rewards page of the NIO app before the check-in was made here, the app checks in by itself and shows the card, which happens more often with the check-in at a random time. Only days with a check-in are collected, and make-up cards are never used. If collecting fails, it is tried again separately without affecting the check-in, at most 4 times a day (not counting the times NIO can't be reached, which are repeated every 30 minutes), and then again after the next day's check-in. The result is written to the check-in entries of the run log and is not pushed separately.

Limited-time events have their own conditions and check-in pages. This version supports the daily points campaign.

## Vehicle dashboard

### Vehicle dashboard cards

Battery · Distance today · Latest trip · Charging details · Home charger · Doors · Windows · Tyres · Software version / GPS · Special modes · Vehicle information · Driving / parking · Seat heating · Connection · Swap voucher alerts · Driving service voucher alerts · Temperature / climate · Maintenance · Lights · Key · Special status · Trip sharing · Proximity control · Swap order · 12 V battery · Device status · Charging order · Remote operations · Swap without driver · Storage · Fridge

Each vehicle status card has a `{ }` button in the top right corner that shows the original RVS JSON behind the card. "Site certificate" in the home charger card opens the fields of the `*.nio.com` certificate (expiry date, issuer, public key and signature algorithm). This is the certificate of the website that provides the home charger API, not an expiry date of the charger itself.

### Service orders

Three cards, "Order overview", "Swap statistics" and "Most used swap stations", followed by a table of all orders that can be expanded. With several cars, only the orders of the chosen car are listed; "All cars" lists everything and says which car each order is for.

### Reading intervals

| Data | Schedule |
|------|------|
| **Vehicle** | Trip recording is on by default: every car in the account is recorded, read every minute while driving and every 5 minutes otherwise, about 300 times a day per car. Cars you don't use for now can be paused one by one. When it is off, only the selected car is read at the configured intervals for driving, daytime (09:00–17:00) and night, and short trips may be missed |
| **Swaps** | On their own schedule, 1 day by default, with 12 hours or 6 hours as options. You can also refresh by hand. The query follows the cursor to the last page |
| **Check-in** | Checked every day at 09:00, with automatic check-in, catching up and manual check-in |

### Using the dashboard

"Full status" at the bottom of the overview page shows a summary by default, and all cards are under "Show all data". Under **Settings → Sync & settings → Appearance & cards** you can change to "Classic list", which shows all cards directly, or "Compact view", which can be filtered by group.

| Action | Description |
|------|------|
| Drag to sort | ⠿ in the top right corner of a card |
| Hide a card | The eye icon in the top right corner of a card. You can undo it right away |
| Show RVS JSON | `{ }` in the top right corner of a vehicle card |
| Show the site certificate | "Site certificate" in the home charger card |
| Sign in, add an account or verify again | Settings → My accounts in the Mac app, "My accounts" in the top right corner of the web version |
| Update a token by hand or import a HAR file | Settings → Sync & settings → Advanced. Vehicle status and swap orders are read again, and the monthly home charger statistics in the HAR file are saved locally |
| Manage several cards | Settings → Sync & settings → Appearance & cards |
| Restore defaults | "Restore defaults" in the list of cards under "Appearance & cards" |

The layout is stored in `card-layout.json` in the account folder. Manual mode uses the data folder.

## Configuration

On macOS, configuration and data are stored in `~/Library/Application Support/local.niomate.app/` by default. The Docker version stores them in `/data`, with the session key separately in `/keys`. The actual configuration path is shown under Settings → Sync & settings → Advanced.

| Relative path | Purpose |
|------|------|
| `settings.env` | Notifications, pushes, reading intervals and APIs entered by hand. `config.env` in the Mac app |
| `profiles/<account folder>/account.env` | Switches of this account for check-in, collecting rewards and opening boxes |
| `owner.json` | Your account, with only a hash of the password. Docker version only. Not included in backups |
| `reader.json` | The key for "AI access", only as a hash. There once it is turned on. Not included in backups |
| `home-assistant.json` | The key for Home Assistant, in the same way |
| `session.enc`, `session.key` | The encrypted sign-in session and its key. Both are needed |
| `profiles/<account folder>/` | Check-in records and card layout of the account, and a data folder for each car |
| `data/` | The database `nio-mate.db`, and the records of manual configuration mode. `trip-answers.db` is the full content of every trip returned by NIO, about 15 MB for several thousand trips. If deleted, it is read again in the background, except for what NIO no longer provides |
| `terrain/` | Terrain data of the areas you passed through, about 0.7 MB each. Downloaded again if deleted |

### Automatic backup

Set a backup password under **Settings → Sync & settings → Backup & export**, then choose where to store the backups. You can use several at the same time:

- **Folder**: another disk in the NAS, or for the Mac an external drive or a mounted NAS folder. With the Docker version, first mount the folder into the container with write access, then enter `/backup` on the page:

  ```bash
  mkdir -p /mnt/disk1/backups/nio-mate && chown 10001:10001 /mnt/disk1/backups/nio-mate
  # Add to docker run: -v /mnt/disk1/backups/nio-mate:/backup
  # Add to volumes in Compose: - /mnt/disk1/backups/nio-mate:/backup
  ```

- **WebDAV**: Jianguoyun, Synology, Alist and others. For Jianguoyun, enter the address `https://dav.jianguoyun.com/dav/nio-mate` and an app password created in Jianguoyun's account settings under security options, third-party app management (账户信息 → 安全选项 → 第三方应用管理). With an `http://` address, the WebDAV account and password are not encrypted on the network, so this is only suitable for your network at home.
- **S3 object storage**: Alibaba Cloud OSS, Tencent Cloud COS, Cloudflare R2, MinIO and other services compatible with S3. First create a private bucket, ideally just for backups, and an access key that can only list, read, write and delete files in it. Enter the address of the bucket itself:

  | Service | Address |
  | --- | --- |
  | Alibaba Cloud OSS | `https://bucket.oss-cn-hangzhou.aliyuncs.com` |
  | Tencent Cloud COS | `https://bucket-APPID.cos.ap-guangzhou.myqcloud.com` |
  | Cloudflare R2 | `https://account-id.r2.cloudflarestorage.com/bucket` |
  | AWS S3 | `https://bucket.s3.us-west-2.amazonaws.com` |
  | MinIO and others you host | `http://192.168.1.2:9000/bucket` |

  The region can usually stay empty, because it is read from the address. With a domain of your own, enter the region of the bucket, such as `cn-hangzhou`. Accounts that started using Alibaba Cloud OSS after March 20, 2025 can't use the default public address above for buckets in mainland China and have to bind their own domain to the bucket first. Backups are stored at the top level of the bucket.

A backup runs every day at 4 am (Beijing time). If the machine was off, it is made up after the next start. After a failure it is tried again every hour, and you are notified after a full day without success. The latest 30 backups are kept in each place. Only backups made by this device are cleaned up, and other files in the folder are not touched.

A backup contains all accounts, cars, records, settings and sign-in details. It is encrypted with the backup password on your machine (AES-256-GCM) before it is written to the storage place. **If you forget the backup password, nobody can open the backups.** Terrain data and `trip-answers.db` are not included. The first is downloaded again, and the second is read from NIO again. For cars that have left the account, NIO no longer provides the original trip data, but the trips, routes and statistics already on the pages are not affected. Your account and the settings of automatic backup itself are not included either, so after restoring, the password of this device still applies. The passwords of household members are restored as well.

To restore, open "Restore from a backup" on the same page. On a new installation where nobody is signed in yet, click "Used NIO Mate before? Restore an automatic backup" on the sign-in page of the web version, or open it from the settings in the Mac app. Restoring replaces all data and restarts automatically. The previous data is moved to `before-restore` in the data folder and kept until the next restore. The Docker version and the Mac app can restore each other's backups. If the original device is still running, stop it first, so that the two don't both check in.

### Exporting and restoring one car

Under **Settings → Sync & settings → Backup & export** you can export the data of the current car: vehicle status, orders, trips, charging, geofences and electricity prices, journeys and parking spot notes, and the original trip data returned by NIO. When restoring, the backup takes priority for the same record, and trips and charging added after the backup are kept. A backup of another car in the account is refused.

To export a car you have sold, open it among the former cars under "My accounts" and export it from its page. Restoring is still done under "Backup & export" as above. Sign in to the account it used to belong to first, and after restoring, it appears among the former cars. Automatic backups don't include the original trip data, so if you want to keep it for a car you have sold, export that car separately.

Exported files don't contain sign-ins, tokens or configuration keys. To move the whole installation, use the automatic backup above, or stop the service and copy the entire data folder and key folder. For Unraid, see [`deploy/unraid`](../deploy/unraid/README.en.md).

### Exporting all data

"Export as spreadsheets" on the same page puts every record of every car, former cars included, into one ZIP file that opens without NIO Mate. Trips, charges and swaps, costs, parking, camping, maintenance, orders, status readings and so on are CSV tables for Excel, Numbers or WPS. Tracks are GPX files, one for each month, which mapping apps can import. `Guide.txt` explains every column. With the interface in Chinese, the names of the tables and columns are Chinese too.

The file contains exact places and times, so take care before you pass it on. It contains no sign-in, VIN or licence plate. It cannot be used for restoring, which takes one of the two backups above. Only administrators can export.

### Letting an AI read your records

AI apps that support MCP can read your records directly, so you can ask in plain words, such as "How much more energy did I use this winter than last?" or "Since which month have swaps become more expensive?" This is off by default. Create a key under **Settings → Sync & settings → AI access** and enter what the page shows in the AI app:

- **Claude Code**: run one command in a terminal.
- **Codex**: add it to `~/.codex/config.toml`.
- **Cursor**: add it to `~/.cursor/mcp.json`.
- **Other apps**: choose the type HTTP (Streamable HTTP), enter the address and add one header.

It can only read. It cannot change records, ask NIO for anything or control the car. What the AI reads is sent to the company that runs it, including the time and distance of every trip and what you paid. Places, coordinates, geofences, journeys, notes and order numbers are left out unless you also turn on "Also allow places".

The key is shown only once, and NIO Mate keeps only its hash. If you lose it, replace it, and the old one stops working at once. After you turn this off, the address no longer answers. Only the person who created the owner account can create a key.

The computer with the AI app must be able to open that address. The Mac app only answers apps on that Mac. The Docker version can be used from any computer at home, or only on the machine itself while there is no owner account. Cloud connectors that require an OAuth sign-in, such as those of AI websites, are not supported yet.

### Manual configuration

Vehicle data can only be read after signing in to a NIO account. Without signing in, swap orders and check-in can use APIs and tokens entered by hand in the configuration file. Change an existing manual configuration in the configuration file. Once signed in, you can also add API addresses under **Settings → Sync & settings → Advanced**. Tokens entered by hand are stored in the local configuration file and have to be updated by hand when they expire.

### Vehicle reading intervals

| Variable | Description |
|------|------|
| `NIO_VEHICLE_POLL_DRIVING_SEC` | Seconds between readings while driving, 900 by default |
| `NIO_VEHICLE_POLL_DAY_SEC` | Seconds between readings while parked from 09:00 to 17:00, 1800 by default |
| `NIO_VEHICLE_POLL_NIGHT_SEC` | Seconds between readings while parked at other times, 3600 by default |
| `NIO_DRIVE_TRACKING` | Trip recording (default 1. With 0, only the intervals above are used) |
| `NIO_PAUSED_CARS` | Cars whose automatic reading is paused. Choose them under Settings → Sync & settings → Data reading |

### Swaps and service orders

| Variable | Description |
|------|------|
| `NIO_CHANGE_API_URL` | Full address of the order API with its parameters, requested with POST. Not needed once you are signed in |
| `NIO_CHANGE_ACCESS_TOKEN` | Token for reading orders. When empty, the vehicle token is used |
| `NIO_CHANGE_POLL_INTERVAL` | Seconds between readings of the orders, 86400 (one day) by default |

### Check-in

| Variable | Description |
|------|------|
| `NIO_CHECKIN_AUTO` | `1` checks in automatically and collects daily cards that did not arrive. With `0` or when missing, only the status is read |
| `NIO_CHECKIN_RANDOM` | With `1`, a random time between 09:00 and 22:00, fixed by date, is used each day. When missing, it is always 09:00 |
| `NIO_RADIO_CHECKIN_AUTO` | With `1`, the NIO Radio listening check-in is completed automatically every day (the API does not verify the listening time), and rewards in the listening calendar that are completed but not collected are collected |
| `NIO_CHECKIN_API_URL` | GET address for reading the status. Leave empty to use the built-in address |
| `NIO_CHECKIN_ACCESS_TOKEN` | Token for reading the check-in. When empty, the vehicle token is used |

Whether you checked in today, and for how many days in a row, is on the connection card under "Full status".

The NIO Radio listening check-in runs in the same schedule as the app check-in. The check-in itself currently gives no points and only adds to the streak. When a reward appears in the listening calendar, it is collected automatically, and physical prizes are left for the app. If the listening check-in fails, it is tried again separately, whether or not the app check-in is done: the interval grows step by step from 5 to 40 minutes, and it continues that day until it succeeds.

### Vehicle notifications

| Variable | Description |
|------|------|
| `NIO_ALERT_LOW_SOC` | Notify when the battery level is below this value (%), default 20, `0` turns it off |
| `NIO_ALERT_COOLDOWN_MIN` | How long to wait before notifying again while the same problem persists (minutes, default 360) |
| `NIO_ALERT_OFF` | Types of notification you don't want. Choose them under Settings → Sync & settings → Notifications |
| `NIO_ALERT_QUIET` | Quiet hours, for example `23:00-07:00`. Afterwards you are only notified if the situation still exists |
| `NIO_LANG` | Language of notifications, pushes, the monthly report, MQTT entity names and the Mac menus: `zh` (default) or `en`. On the Mac it follows the system when not set. You can also change it under Settings → Sync & settings → Notifications. The language of the interface is chosen separately on each device under Settings → Sync & settings → Appearance & cards and follows the browser or system by default |
| `NIO_NOTIFY_WEBHOOK` | Push address: a group bot in Feishu, WeCom or DingTalk, or any address that accepts JSON |
| `NIO_TELEGRAM_BOT_TOKEN` | Token of the Telegram bot |
| `NIO_TELEGRAM_CHAT_ID` | ID of the Telegram chat that receives the pushes |
| `NIO_TELEGRAM_API_ORIGIN` | Optional. If you can't reach the official Telegram address, enter the address of your own reverse proxy. It can only be set in `settings.env` (`config.env` in the Mac app) or as an environment variable |

The macOS version shows system notifications. The Docker version needs a push address, which you enter under Settings → Sync & settings → Notifications. You can fill in only the webhook or only Telegram, and if both are filled in, both are used. Messages that could not be sent are tried again after 1 minute, 5 minutes, 15 minutes and 1 hour, and the reason for the failure is recorded in the log. If you quit the app in the meantime, they are not sent later. Alerts for arriving and leaving are turned on for each place under "Geofences".

**Pushing to Telegram**:

1. Find [@BotFather](https://t.me/BotFather) in Telegram and send `/newbot` to create a bot. You receive the bot token.
2. Open the chat of the new bot and send it a message. A bot can't contact anyone who has not contacted it before.
3. Send a message to [@userinfobot](https://t.me/userinfobot) to get your own numeric ID, and enter it as the chat ID. To push to a group, add the bot to the group first and enter the ID of the group (a negative number).
4. Save by clicking "Save and send a test report". The device that runs NIO Mate must be able to reach `api.telegram.org`.

### Monthly driving report

After 9 am (Beijing time) on the 1st of each month, a summary of the previous month is sent: distance, number and cost of swaps and charges, parking fees, maintenance, fixed costs, total costs, and a comparison with the month before. If the machine was off at that time, it is sent after the next start, and only once per month. Channels that failed are tried again every hour for at most one day.

- The swap orders are read once before sending, so that swaps at the end of the month are not missed.
- Nothing is sent during quiet hours. It is sent when they end.
- There is no comparison if recording didn't cover the previous month from its start. If some charges or swaps have no cost recorded, only the distance is compared.
- Pushes pass through services such as Feishu and Telegram, so the monthly report only contains car names and numbers, without station names or places.
- If you don't need it, turn off "Monthly driving report" under "Notifications".

### Home Assistant

Home Assistant can read straight from the Docker version, without an MQTT server:

1. Install the "NIO Mate" integration in Home Assistant, see [ha-nio-mate](https://github.com/icekale/ha-nio-mate/blob/main/README.en.md).
2. Make a key in NIO Mate under **Settings → Sync & settings → Home Assistant**.
3. Back in Home Assistant, go to **Settings → Devices & services → Add integration**, choose NIO Mate and enter the address and the key.

Every car brings entities for battery level, range, odometer, charging, door lock, each door and window, tyre pressure, temperature, position and its picture. There is also a card for your dashboards that looks like the widget of the Mac app. Tap it to see everything about the car.

Home Assistant picks up the latest reading every 30 seconds. NIO Mate still reads the cars at its own intervals, so NIO gets no extra requests. Home Assistant can only read. It can't change records or control the car.

The position is shared as well unless you turn off "Share the position too". Then the car is not on the map in Home Assistant, and everything else stays the same. The key is shown only once. Replacing it or turning access off ends the old one at once, and the key for "AI access" is not affected. Only the person who created the account can make a key. Family members who are administrators only see MQTT on this page.

The Mac app only answers its own Mac. Use MQTT for it, as described below; the card works there too. Turn on only one of the two, or every car shows up twice. The page warns you when both are on.

### MQTT and Home Assistant

Go to **Settings → Sync & settings → Home Assistant**, turn on "Publish to MQTT" under "Over MQTT", enter your own MQTT server and save. It is off by default. Every car in the account publishes its battery level, range, odometer, temperature, charging, door lock, each door and window, tyre pressure, modes such as guard and camping, update progress, position and current geofence, and sends events for trips, charging and swaps, arrivals and departures, and software updates. Once Home Assistant is connected to the same server, the cars appear automatically. Other software that supports MQTT can read them too.

The published content includes the position of the car, so please control access to your MQTT server carefully. For topics and fields, see [mqtt.md](contracts/mqtt.md) (in Chinese).

### Reward tasks and mystery boxes

| Variable | Description |
|------|------|
| `NIO_WELFARE_AUTO_COMPENSATE` | With `1`, yesterday's missed check-in is made up automatically, only when NIO marks it as possible (uses a make-up card) |
| `NIO_WELFARE_AUTO_CLAIM` | With `1`, rewards clearly marked as ready to collect are collected automatically |
| `NIO_WELFARE_AUTO_CLAIM_CENTER` | With `1`, rewards that are completed but not collected in the task centre (`resource_id=5`) and in communities you have joined are collected automatically. Mystery boxes received this way are left to the switch for opening boxes |
| `NIO_WELFARE_AUTO_BROWSE` | With `1`, tasks that only need to be reported are completed automatically: reading articles and watching videos (waiting as the rules require), sharing posters and viewing campaign pages (after accepting the task, the matching event is reported and the progress checked. Tasks that require real charging, an upgrade or scanning a code in a store are not attempted). What NIO does not count is tried again after 6 hours, then after twice as long each time, up to every 7 days. The rewards are still collected by the switches for collecting rewards |
| `NIO_WELFARE_AUTO_DAILY` | With `1`, the extras of the rewards square are completed automatically: the daily visit `life_view` to the surprise shop (only reported when NIO says clearly that today's visit is missing, at most 3 times a day and at least 3 hours apart, and only recorded as done once NIO counts it), collecting daily cards that did not arrive (including those of earlier days), and confirming the pop-up of pending rewards |
| `NIO_MYSTERY_BOX_AUTO_OPEN` | With `1`, mystery boxes among the rewards are opened automatically (off by default) |
| `NIO_MYSTERY_BOX_CHANNEL` | Channel used in the request for opening a box: `Android` (default) or `iOS` |
| `NIO_MYSTERY_BOX_BLACKBOX` | Optional. A Tongdun Black-Box entered by hand (it expires). If empty, it is created automatically, on the Mac with the system WebView and in the Docker version with a local profile written purely in Rust |
| `NIO_MYSTERY_BOX_APPVER` / `NIO_MYSTERY_BOX_DEVICE_ID` | Optional. Also sends the app version and device number. The H5 flow doesn't send them by default |
| `NIO_LANDING_BOX_AUTO_OPEN` | With `1`, mystery boxes on campaign pages are opened automatically (one by one if the batch API fails) |
| `NIO_GROUP_BOX_AUTO_RECEIVE` / `NIO_GROUP_BOX_LINKS` | With `1`, mystery boxes from group chats are collected automatically. Copy the links from the group chat and separate them with commas or new lines. `group_id:instance_id[:plan_id]` is accepted too. What could not be collected is tried again after 6 hours |
| `NIO_ONVO_DAILY_AUTO` | Only for ONVO accounts. With `1`, the "Daily card" of the ONVO app is scratched automatically after 9 am every day and the prize is collected. Scratching it counts as the check-in. At most one card is scratched per check, and after a refusal by ONVO it is not tried again that day |
| `NIO_ONVO_AUTO_CLAIM` | Only for ONVO accounts. With `1`, rewards that are ready to collect in the ONVO rewards centre are collected automatically. Not verified with a real reward yet |
| `NIO_FIREFLY_CHECKIN_AUTO` | Only for Firefly accounts. With `1`, it checks in automatically after 9 am every day, the same as on the "Me" page of the Firefly app. The state is read first and nothing is sent if today is done. After a failure it is tried again 6 hours later. Missed days are not made up |
| `NIO_FIREFLY_BROWSE_AUTO` | Only for Firefly accounts, off by default. With `1`, the tasks of the Firefly season that only ask you to look at something are done after 9 am: articles and shop items are found with the search of the Firefly community and reported as seen with your account. Only tasks that are in your list and not finished are done. Nothing is liked, shared, posted or exchanged, and the season is not joined for you. If Firefly does not count it, it is tried again 6 hours later, then after twice as long each time, 7 days at most |
| `NIO_ACTIVITY_AUTO_CHECKIN` / `NIO_ACTIVITY_IDS` | With `1`, you are checked in automatically to events you signed up for. Enter event collection ids in `NIO_ACTIVITY_IDS` (separated by commas), or leave it empty to find online events in the event list automatically |

Opening a mystery box is a separate API, `POST /moat/2001244/n/a/app/interact/mystery_box/open`, and the request must carry the header `Black-Box` (the device fingerprint of Tongdun). The program looks for rewards with `award_type=lottery` among the reward tasks and uses their `award_id` as `plan_id`. It first reads `plan_info` to confirm that the campaign is running and chances are left, and then creates a fingerprint on the spot and opens the box. The Mac app opens the campaign H5 page in a hidden window (the WebView built into the system), loads `palm.nio.com/static/fm.js` and takes the fingerprint from the callback with `window._fmOpt = { partner: "nio", appName: "community-app-h5", fpHost: "https://palm.nio.com" }`, with a new fingerprint for each box. The Docker version starts no browser. It uses a device profile derived from a random local seed, calculates the fields in Rust and fetches a new `tokenId`. If `NIO_MYSTERY_BOX_BLACKBOX` is set, the value entered by hand is used first. When the Mac app is connected to a server, the server creates the fingerprint, and if the desktop WebView fails or times out, it falls back to the pure calculation automatically. The "Daily card" of ONVO uses the same fingerprint mechanism (`appName=alps-personalized-marketing-h5`, with the page at `app.onvo.cn`) and can also be overridden by hand with `NIO_MYSTERY_BOX_BLACKBOX`. Prizes such as vouchers and points are then issued through `mystery_box/receive`. For physical prizes (`mall` / `car_mall`) you still have to enter the delivery address in the app. No request is sent once the campaign has ended or no chances are left. Risk control errors are retried once with a new fingerprint, and after a failure the same campaign is not tried again for 6 hours. A box that was received but not opened is kept for 7 days (counted from the start if the campaign has not started yet) and only given up earlier when the campaign ends. For the survey of these APIs, see [nio-app-activity-survey.md](nio-app-activity-survey.md) (in Chinese).

Each rewards check also reads, without changing anything, the points balance, the progress of the check-in streak badge, and the task lists of the task centre (`resource_id=5`) and of the communities you have joined, and shows them in the "Automatic tasks" panel.

The reporting rules for browsing tasks come from the official configuration (currently staying for 15 seconds and scrolling to the end). The program waits as the rules require before reporting. There is no usable API for reading group messages, so for mystery boxes from group chats you have to paste the links into `NIO_GROUP_BOX_LINKS`. Signing up for an event requires choosing a session and ticket type and filling in a form, and may take up a place or cost money, so it is not automated. Only events you have already signed up for are checked in automatically.

### Mac menu bar

`NIO_TRAY_DISPLAY` sets what the menu bar shows, in this order and separated by commas. The default is `soc,range`. You would usually choose it under **Settings → Sync & settings → Menu bar**.

| Name | Shows |
|------|------|
| `soc` | Battery level |
| `range` | Rated range |
| `actual_range` | Actual range |
| `vehicle_state` | Vehicle state |
| `mileage` | Odometer |
| `orders` | Number of orders |

## Data files

| File | Content |
|------|------|
| `nio-mate.db` | Database: position samples, trips, charging and swaps, geofences, journeys and parking spot notes |
| `vehicle.json` | The vehicle status from the latest reading |
| `change.json` | Swaps and service orders |
| `checkin.json` | The result of the check-in |
| `history.json` | Position and battery level of the car's last 2,000 reports |
| `last-fetch.json`, `last-fetch-change.json`, `last-fetch-checkin.json` | When the vehicle status, the orders and the check-in were last read, and whether that worked |
| `fetch-log.json` | The last 500 entries of the log |
| `card-layout.json` | The order of the cards and which ones are hidden |
| `power.json` | Status of the home charger and the energy of each day. It can only be imported from a captured HAR file, because the program can't read it itself |
| `journey-history.json` | Start and destination of recent trips; no longer used by the pages now that "Routes by day" reads the trip log |
| `daily-history.json` | How far you drove each day |

### Sampling

- **Time of the vehicle status**: the pages show when the car reported (`sample_time`), not when NIO Mate read it. While the car has nothing new to report, reading more often does not change the time
- **History of position and battery level**: an entry is added to `history.json` only when the car has reported something new, so one report is never recorded twice
- **Page refresh**: open pages read the local files again every so often, which does not cause more requests to NIO. How often NIO is asked depends only on the reading intervals above
- **Trends**: choose the last 7 days, the last 30 days, the last 12 months or everything, and all charts change together. Up to 30 days they are by day, and by month beyond that. The overall energy use by month includes parking, is calculated from the battery level before and after each trip and is only shown from 100 km. Battery level and temperature start when you began using the app
