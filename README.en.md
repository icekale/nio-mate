<h1 align="center">NIO Mate</h1>

<p align="center">
  A local dashboard for NIO owners: records trips, charging and battery swaps automatically, and works out what the car costs you.<br>
  Install it on a Mac, or run it with Docker on a NAS.
</p>

<p align="center">
  <a href="https://github.com/icekale/nio-mate/releases/latest"><b>Download</b></a>
  &nbsp;·&nbsp;
  <a href="#what-it-does"><b>Features</b></a>
  &nbsp;·&nbsp;
  <a href="#install"><b>Install</b></a>
  &nbsp;·&nbsp;
  <a href="docs/configuration.en.md"><b>Configuration</b></a>
  &nbsp;·&nbsp;
  <a href="#changelog"><b>Changelog</b></a>
  &nbsp;·&nbsp;
  <a href="README.md"><b>中文</b></a>
</p>

<p align="center">
  <img alt="Version" src="https://img.shields.io/badge/version-2.19.0-16a34a">
  <img alt="macOS" src="https://img.shields.io/badge/macOS-14%2B-111827">
  <img alt="Docker" src="https://img.shields.io/badge/Docker-amd64%20%7C%20arm64-2496ED">
  <img alt="License" src="https://img.shields.io/badge/license-AGPL--3.0-blue">
</p>

<p align="center">
  <img src="docs/images/en/web-home.webp" alt="Web version home page: battery level, range and where the car is parked, a row with lock, doors and windows, tyre pressure, temperature, warnings and odometer, then the latest activity, this month and which car to charge">
</p>

<p align="center"><sub>The screenshots show demo data. The window frame and desktop background in the Mac screenshots are illustrations.</sub></p>

NIO Mate signs in to your own NIO, ONVO or Firefly account, reads the vehicle status at regular intervals, and turns it into trip, charging, cost and battery records on your own machine. You can sign in to several accounts at once. All cars are in one list, and every one of them is recorded. It only reads the vehicle status and has no functions for controlling the car remotely.

> [!NOTE]
> So far it only works with accounts registered in China. If you own a NIO in the EU and would like to help test a European version, please [get in touch](https://niomate.net/en/feedback.html).

## What it does

- **Vehicle status**: battery level, range, doors and windows, lock, tyre pressure, temperature and software version. Anything unlocked, left open or with the wrong tyre pressure is marked.
- **Charging plan**: see several cars together: which one to charge first, how long each has been parked and whether the 12 V battery is low. You can set the number of charging spots and the thresholds yourself.
- **Trips**: records the route, distance and energy use of every drive automatically and draws curves of speed, power and altitude. Drives on the same route can be compared. Trips from about three years before the installation are added from NIO, also with route, start, destination and energy use. Supports automatic categories, categorizing several trips at once, and export as CSV and GPX.
- **Places**: all routes, cities visited, regular places, battery drain while parked and parking spot notes. Geofences are drawn on a map and can have electricity prices, parking fees and alerts for arriving and leaving.
- **Charging and swaps**: battery level before and after each swap and the price per kWh, how many free swaps were used, how many are left and how much they saved, a swap map, how many batteries a swap station has right now, charging curves and the expected time to full, as well as service orders and maintenance costs. Earlier charging is estimated from the battery levels of your trips, and its cost can be estimated if it took place in a geofence with an electricity price.
- **Battery**: how the energy the battery holds when full changes by month and distance, how much it loses per day while parked, real range and how it differs between seasons, energy use at different speeds, and charging habits. For cars that have swapped batteries, distance and energy use are calculated for each battery separately.
- **Statistics**: distance, energy use and costs for the last 12 months, the last 30 days, the last 7 days or by year, compared with a year earlier. Click a bar to see each day of that month. Also how far you typically drive in one trip and what that makes per year. Battery rent is read from NIO bills automatically and counted as a cost together with insurance, and the petrol money saved compared with a petrol car is calculated too. There are also driving habits, assisted driving, trends, a driving calendar, comparisons with the same period, a year in review, achievements and posters.
- **Notifications**: low battery, car not locked, charging finished, abnormal tyre pressure, vehicle warnings, arriving at or leaving a geofence, parked for too long, low 12 V battery, free swaps or insurance about to expire and more. Each type can be turned off on its own, and you can set quiet hours.
- **Rewards**: check-in calendar, daily points check-in, task progress, and stock alerts for swap vouchers and driving service vouchers. Making up missed check-ins, collecting rewards and opening mystery boxes automatically are off by default.
- **Integrations**: connect to Home Assistant, directly or over MQTT. Entities for battery level, doors and windows, charging, position and more appear automatically, and there is a card for your dashboards. Notifications and the monthly driving report can also be pushed to Telegram, Feishu, WeCom, DingTalk or your own webhook. With "AI access" turned on, AI apps that support MCP can read your records, so you can ask in plain words.

What you can see depends on the car model and the rights of the account. Items NIO does not return are shown as "—" or hidden automatically.

## Interface

### Mac app

The main window switches between cars and functions in the sidebar and follows the light or dark appearance of the system:

<p align="center">
  <img src="docs/images/en/mac-window.webp" alt="Main window of the Mac app: the sidebar lists cars and functions, and the right side shows the battery level, range and status of the current car">
</p>

The menu bar panel (left) opens with a click on the icon, and the desktop widget (right) stays on the desktop. Both can show one car or all cars:

<p align="center">
  <img src="docs/images/en/mac-tray.webp" alt="On the left, the menu bar panel with battery level, range, lock, check-in and rewards. On the right, desktop widgets for one car and for two cars">
</p>

The widget is off by default. Turn it on in the right-click menu of the menu bar icon, and right-click the widget to choose Small or Medium. NIO Radio has its own widget, so you can listen to programmes from the desktop.

To line it up with system widgets such as Weather and Calendar, use the system widget: right-click an empty part of the desktop, choose Edit Widgets, search for NIO Mate and drag it to the desktop or Notification Center.

### Web version

The Docker version is viewed in a browser. The "Statistics" page shows charging and swaps, distance, energy use and costs together, starting with the last 12 months compared with a year earlier:

<p align="center">
  <img src="docs/images/en/web-stats.webp" alt="Statistics: distance, costs, energy use and swaps of the last 12 months compared with a year earlier, with the distance and energy cost of each month">
</p>

"Battery & range" uses earlier trips to estimate how much energy the battery holds when full in each month, and how much it loses per day while parked:

<p align="center">
  <img src="docs/images/en/web-battery.webp" alt="Battery and range: real range, battery left on arrival at regular places, battery health, rated range when full and battery drain while parked by month">
</p>

### Full status

The home page marks an unlocked car, open doors and a wrong tyre pressure in yellow. Open "Full status" at the bottom for battery, body, tyres, cabin and software:

<p align="center">
  <img src="docs/images/en/web-details.webp" alt="Home page: a row that marks the unlocked car, open doors and sunroof and low tyre pressure, and below it the opened full status with five summary cards">
</p>

## Mac app or Docker version

The two versions have essentially the same functions. You only need one of them.

| | Mac app | Docker version |
|---|---|---|
| Suited for | You use a Mac every day and want the vehicle status in the menu bar | You have a NAS or a machine that is always on and want to record without gaps |
| Viewing | App window, menu bar panel, desktop widget | Browser on a computer or phone |
| Notifications | System notifications, plus Telegram and webhook | Telegram, webhook |
| Recording | The app has to keep running. Nothing is recorded while the Mac sleeps | Records as long as the container is running |

If you have both, the Mac app can [connect to the Docker version](#connecting-the-mac-app-to-a-server) and show its data directly, without reading from NIO twice.

## Install

### Mac

Requires macOS 14 or later.

1. Download the DMG from [Releases](https://github.com/icekale/nio-mate/releases/latest) and drag the app to Applications. With Apple silicon, choose the file with `arm64` in its name, with Intel the one with `intel`. v2.12.3 and earlier have no package for Intel. If you are not sure, open the Apple menu in the top left corner and choose About This Mac.
2. Allow and open the app as described below.
3. Go to **Settings → My accounts**, choose the brand and sign in with your phone number and an SMS code. NIO accounts can also use a password. The app reads your cars automatically and starts recording.

If you used the older `nio-dash-plus`, the first start copies its configuration, sign-in and earlier data automatically.

> [!WARNING]
> **The app has no Apple developer signature and is not notarized.** macOS blocks it the first time you open it and says that the developer cannot be verified or that the file is damaged. Only download it from the Releases of this repository, and allow it like this:
>
> 1. Double-click the app once and close the message.
> 2. Open System Settings → Privacy & Security and click Open Anyway near the bottom of the page.
> 3. If there is no such button, run `xattr -dr com.apple.quarantine "/Applications/NIO Mate.app"` in Terminal and open the app again.

### Docker

The image supports x86_64 and arm64. Data and keys are stored in two separate volumes:

```bash
docker run -d --name nio-mate --init --restart unless-stopped \
  --read-only --tmpfs /tmp:rw,nosuid,nodev,mode=1777,size=64m \
  --cap-drop=ALL --security-opt no-new-privileges:true \
  -p 127.0.0.1:17861:17861 \
  -v nio-mate-data:/data -v nio-mate-keys:/keys \
  ghcr.io/icekale/nio-mate:latest
```

Open [http://localhost:17861](http://localhost:17861/), sign in to your account and switch between cars at the top. For Unraid, see the [deployment guide](deploy/unraid/README.en.md).

Docker Hub has the same image. If `ghcr.io` can't be reached, or your NAS only downloads from Docker Hub, change the last line to `icekale/nio-mate:latest`.

The pages follow the language of your browser. Notifications, the monthly report and Home Assistant entity names are in Chinese unless you choose English under **Settings → Sync & settings → Notifications** or add `-e NIO_LANG=en`.

You can also build it yourself in the source folder with `docker compose -f apps/session/compose.yaml up -d --build`, and stop it with `docker compose -f apps/session/compose.yaml down`.

#### Access on the local network

By default the port is only bound to `127.0.0.1:17861`. For access on the local network, change it to `-p 17861:17861` with `docker run`, or set the port in `apps/session/compose.yaml` to `"0.0.0.0:17861:17861"` with Compose (preferably behind an HTTPS reverse proxy as well). Then open the address on your network, for example `http://192.168.1.10:17861`, and create your own account first. After that, all pages and APIs require signing in, and a sign-in lasts 30 days. After 10 wrong passwords from the same source address, no more attempts are possible for 10 minutes.

You can also set the password directly when deploying, with `-e NIO_WEB_PASSWORD='your access password'` (with Compose, in `.env`). In v2.9.1 and earlier this is the only way. To change the password, or if you forgot it or never set one, see [Owner account](docs/configuration.en.md#owner-account).

Once the account exists, you can give family and friends their own passwords in the "Household members" section of **Settings → My accounts**, and choose which cars they see and whether they can only view the vehicle status or also operate the dashboard. See [Household members and permissions](docs/configuration.en.md#household-members-and-permissions).

#### Remote access

There are two ways to use it away from home. Neither needs a public IP address or an open port on the router:

- **Tailscale**: only devices signed in to the same account can connect, and nothing is public. The Android app has it built in.
- **Cloudflare Tunnel**: gives you an HTTPS address that opens in any browser, which suits family members. It needs a domain managed by Cloudflare.

Setting up Cloudflare Tunnel:

1. First create the account on the local network, or set `NIO_WEB_PASSWORD`. The sign-in page will be public on the internet, so use a long password that you don't use anywhere else.
2. In the [Cloudflare dashboard](https://dash.cloudflare.com/), open Networking → Tunnels, create a tunnel, choose Docker as the environment and note the long string after `--token` in the command. It is the password of this tunnel. Don't give it to anyone.
3. Start cloudflared:
   - With Compose, add `TUNNEL_TOKEN=your-token` to `.env` in the source folder, then run `docker compose --env-file .env -f apps/session/compose.yaml --profile tunnel up -d` there.
   - For Unraid or `docker run`, see the [deployment guide](deploy/unraid/README.en.md#remote-access-cloudflare-tunnel).
4. Go back to the Routes page of this tunnel, click Add route → Published application, and enter a subdomain (such as `nio`) and your domain. The Service URL is `http://session:17861` with Compose, and `http://LAN-IP-of-the-server:17861` otherwise.
5. Open `https://nio.your-domain` over mobile data. If you see the sign-in page, it works.

Cloudflare can see everything that passes through it. A single uploaded file can't be larger than 100 MB. Someone who enters a wrong password 10 times only locks out themselves, not others.

#### Connecting the Mac app to a server

If the Docker version runs on a NAS, the Mac app can show its data directly. Open **Settings → My accounts → Connect to a server**, click "Search the local network" or enter the dashboard address yourself (such as `192.168.1.10:17861`), then enter the access password. Once connected:

- Pages, the menu bar and system notifications all come from the server. This Mac no longer reads from NIO, checks in or runs automatic tasks.
- Signing in and changing settings apply to the server. Each device chooses its own car to show. The Mac only stores an access credential, not the password.
- The Mac has to be able to reach the server. Away from home you can connect through Tailscale, for example.

After disconnecting, this Mac goes back to its own sign-in and records.

#### iPhone: add to Home Screen

There is no iPhone app, but you can add the dashboard to the Home Screen and open it full screen like an app:

1. Open the dashboard in Safari and sign in.
2. Tap **Share**, then **Add to Home Screen**. In recent versions of Safari, **Share** is under **⋯**.
3. If there is an **Open as Web App** switch, leave it on, then tap **Add**. Older systems without the switch need v2.17.0 or later to open it full screen.

The first time you open it from the icon, you may have to enter the access password again. You then stay signed in for 30 days. The icon remembers the address you added, so to use it away from home, open the dashboard at its [remote access](#remote-access) address before you add it. System notifications and the home screen widget are only in the Android app. On an iPhone you can get notifications through Telegram.

#### Android

The Android app is a client for the Docker version and shows the pages of the server. The phone does not read from NIO, and turning it off does not affect recording. It needs a 64-bit phone with Android 10 or later. Versions after v2.7.7 come with the package `NIO-Mate-version-android.apk` in [Releases](https://github.com/icekale/nio-mate/releases/latest), and you can also [build it yourself](apps/android/README.md) (in Chinese).

Download it with the phone's browser, tap it to install, and allow the browser to install apps when asked. The app is not in any app store, and some phones show a further warning. Only download it from the Releases of this repository. If you built the app yourself before, its signature is different: uninstall it first, then install this one and enter the server address and access password again. All records are on the server and are not affected.

The first time you open it, it searches the local network for a server. When it finds one, you only need to enter the access password. You can also enter the address yourself. The app only stores an access credential, not the password, and you don't have to sign in again until the password is changed. To change the server, use "My accounts" in the top right corner.

- **Notifications**: notifications created by the server appear as system notifications. The app checks about every 15 minutes, and less often when the phone saves power. If you need to know right away, set up Telegram or a webhook as well.
- **Remote access**: press and hold the app icon, tap the remote access entry and choose one of two ways. At home the app still connects directly.
  - **Public address**: enter the HTTPS address of the [Cloudflare Tunnel](#remote-access) above. Keep the local address as the server address, so that the app uses the local network at home and Cloudflare only when you are out.
  - **Tailscale**: built into the app. It does not take up the system VPN, and other VPN or proxy apps can stay on. Tailscale has to be installed on the server first. Then sign in to the same account and choose which device is the server. If you wrote your own Tailscale access rules, allow this phone to reach port 17861 of the server.
- **Home screen widget**: shows the battery level, range, lock and charging of one car, updated about every 15 minutes and when you leave the app. It follows the current car by default. Press and hold the widget and open its settings to fix it to one car.

### Updating

Once a day the app asks the [NIO Mate website](https://niomate.net/en/) and GitHub for the latest version. It notifies you once about a new version and lists the changes and steps under **Settings → App updates**. It never downloads or installs anything by itself. If GitHub can't be reached, the website is enough to find and download it. You can turn the check off under Settings → Sync & settings → Notifications.

- **Mac app**: download the new DMG (`arm64` for Apple silicon, `intel` for Intel), quit NIO Mate with ⌘Q, drag the new app to Applications and choose Replace.
- **Docker version**: run `docker pull ghcr.io/icekale/nio-mate:latest`, remove the old container and start it again with the same command as before.
- **Android app**: download the new package and install it over the old one. Your sign-in and settings are kept.
- **Docker Compose**: update the code in the source folder and run `docker compose -f apps/session/compose.yaml up -d --build` again. For Unraid, see the [update guide](deploy/unraid/README.en.md#updating).

Your sign-in, trips and settings are all kept. With the Docker version, do not delete the two volumes or folders that hold the data and keys.

#### Keep records outside the container

If a page says that `/data` is not mounted, or that the records only exist inside the container, `/data` was left out when the container was started. Your sign-in, trips and settings are all inside the container and will be lost if it is removed or updated.

If you have just installed it and never signed in, remove the container and start it again with the [command above](#docker). If there are records already, **do not remove the container yet**. Copy the records into two volumes:

1. Run `docker volume ls`. If `nio-mate-data` or `nio-mate-keys` already exists, it may hold earlier records, so use other volume names in the commands below.
2. Stop the container, copy the data, and keep the old container under another name:

   ```bash
   docker pull ghcr.io/icekale/nio-mate:latest
   docker stop nio-mate
   docker cp nio-mate:/data/. - | docker run --rm -i -v nio-mate-data:/data ghcr.io/icekale/nio-mate:latest tar -xC /data
   docker cp nio-mate:/keys/. - | docker run --rm -i -v nio-mate-keys:/keys ghcr.io/icekale/nio-mate:latest tar -xC /keys
   docker rename nio-mate nio-mate-old
   ```

   If one of the two `docker cp` commands reports an error, do not continue.

3. Start it again with your original command, adding `-v nio-mate-data:/data -v nio-mate-keys:/keys`. With Compose, add these two volumes as shown in the [installation guide](https://niomate.net/en/install.html#nas). Compose replaces the old container directly when it starts.
4. Open the dashboard and check that the message is gone and that your sign-in and trips are there. Then run `docker rm nio-mate-old`.

If your NAS only has a graphical interface, first export a backup of each car under Settings → Sync & settings → Backup & export. Export cars you have sold from their own page among the former cars. Then map both `/data` and `/keys` to folders or volumes on the NAS, create the container again, sign in and restore the cars one by one.

## Data and privacy

Records, routes, configuration and sign-in details are all stored on your own devices. This project has no server and collects no usage data. Only what you enter yourself when you [report a problem](https://niomate.net/en/feedback.html) on the website is sent to the maintainer. Sign-in details are stored encrypted, and your NIO password is not stored. While running, it connects to these services:

| Service | Purpose | What is sent |
|---|---|---|
| NIO | Signing in, reading the vehicle status and orders, check-in and rewards, as well as battery levels before and after swaps, daily distance and energy use, earlier trips and the route and energy use of each trip, battery rent bills and the number of free swaps | Your sign-in authorization. With opening mystery boxes automatically or the automatic daily card of ONVO turned on, a device fingerprint is sent as well |
| NetEase Yidun | Only loaded when signing in requires a security check | The verification steps |
| Amap | Base map | The map area you are viewing |
| OpenStreetMap | Turns parking positions into place names. Once you enter an Amap key, Amap is used instead | The coordinates of parking places are sent automatically in the background, without parking inside geofences and positions while driving. You can turn this off under Settings → Sync & settings → Advanced. When you click the place name lookup under "Places", the listed places are sent, including stops on the way of joined trips |
| NIO (without your sign-in authorization) | Looks up the name and release date of software versions | The vehicle number and software version number. Once a version has been found, it is not sent again |
| NIO charging map | Finds the positions of swap stations, and provides the charging map and the long trip planner | The names of swap stations you have visited are sent automatically in the background. You can turn this off under Settings → Sync & settings → Advanced. Opening the "Charging map" sends the position of the car or the centre of the map (to about 100 m). Searching and planning send the place names you enter, the start and destination of the route, the car model, the energy use and the battery size in kWh. None of this includes your account or vehicle number |
| Amazon public data (Copernicus terrain) | Calculates how far a trip climbed | Which area of about 100 by 100 km you passed through, without route, account or vehicle information. Each area is only downloaded once. You can turn this off under Settings → Sync & settings → Advanced |
| Open-Meteo | Looks up the temperature of earlier trips | The approximate position (to about 10 km) of the start and destination of earlier trips and the month are sent automatically in the background, without route, exact date, account or vehicle information. Each area is only looked up once for each month. You can turn this off under Settings → Sync & settings → Advanced |
| NIO Radio | Reads programmes, covers and audio after you turn the radio on. Mac app only | No account or vehicle information. Off by default |
| Eastmoney | Reads the petrol prices of all provinces once a day to calculate the petrol money saved | No account, vehicle or position information. The prices of the whole country are read every time |
| NIO Mate website, GitHub | Checks for a new version once a day. The Android app downloads its updates from there | No vehicle or account information. You can turn this off under "Notifications" |
| Telegram, webhook, MQTT | Pushes notifications and the monthly report, and connects to Home Assistant. Only active once you fill them in | The content of the notification. The monthly report only contains car names and numbers. MQTT includes the position of the car |

With "AI access" turned on, an AI app that has the key reads your records and sends what it reads to the company that runs it, including the time and distance of every trip and what you paid. Places need a separate permission. This is off by default, and NIO Mate itself does not connect to any AI service.

With Home Assistant access turned on, the Home Assistant that has the key reads the status of your cars, including their position unless you turn that off. This is off by default.

Sign-ins expire, and you then have to sign in again. Existing records are not affected. Automatic check-in, collecting rewards and similar functions submit requests to NIO with your account. Decide for yourself whether to turn them on.

## More information

- [Usage and configuration](docs/configuration.en.md): how long a sign-in lasts, check-in rules, reading intervals, backup and restore, environment variables and data files.
- [MQTT topics and fields](docs/contracts/mqtt.md) (in Chinese)
- [Deploying on Unraid](deploy/unraid/README.en.md)

## Development

Run the following commands in the root of this repository with Node.js 22 and npm. Node is only used to build the front end and run the front-end tests. The packaged desktop app and the Docker image don't need it.

```bash
npm ci
npm run typecheck
npm test
npm run build
node scripts/build-tauri.mjs
cargo run -p nio-mate-desktop
```

To build the desktop app on macOS:

```bash
cargo build --release -p nio-mate-desktop
node scripts/bundle-tauri-app.mjs
```

This creates `release/NIO Mate.app`. Without an Apple developer certificate, a local ad hoc signature is used. The background service `nio-mated` is compiled into the same program, and the app runs it as a separate process. It does not depend on Electron or Node.

### Front-end development

The desktop app and Docker share the Rust service `nio-mated`. On a NAS, use the Docker method above, and for Unraid see [`deploy/unraid`](deploy/unraid/README.en.md). If you only change the front end, start the Docker dashboard above and sign in first, then run:

```bash
npm ci
npm run dev
```

The development server forwards `/api` and `/data` to `http://localhost:17861`. Set `NIO_DEV_BACKEND` if the back end is at another address. Forwarding does not work if the dashboard has an access password. Choose a page at the top; it is the same page as in the web version and the Mac app. The trip log, charging and swaps, software updates, and cars and batteries are not in `src/`, so look at them in the dashboard. The design variables of the sign-in page and the web version are in `apps/web/tokens.css`.

### Project structure

```
├── src-tauri/          # Tauri desktop shell (menu bar, tray, sign-in, mystery box fingerprint)
├── src/                # React front end
│   ├── components/     # Dashboard, settings, drag-and-drop grid
│   ├── hooks/          # Card layout
│   └── lib/            # RVS normalization, check-in, storage, configuration
├── crates/             # Rust service: sign-in sessions, reading and scheduling, database, API
├── apps/               # Docker web interface, image and Compose configuration
├── scripts/            # Desktop packaging, contract tests
├── deploy/             # Unraid deployment example, .env template
└── release/            # Build output (not committed to Git)
```

## Acknowledgements

- Developed from [real3841/NIO-Dash](https://github.com/real3841/NIO-Dash/tree/566879f00479e66b691c6c6d5c74e066f1956651), later restructured and renamed NIO Mate.
- Vehicle data format and error categories: with reference to [genelee26/ha-nio](https://github.com/genelee26/ha-nio).
- Vehicle list and read-only status requests: with reference to [geek981108/hang_nio_to_death](https://github.com/geek981108/hang_nio_to_death).
- Official website session and check-in responses: with reference to [daeryou1/nio-checkin-generic](https://github.com/daeryou1/nio-checkin-generic) and [xubeihua/nio-loon-sign](https://github.com/xubeihua/nio-loon-sign).
- Car pictures: the picture NIO returns for each car is preferred, with the colour and wheels of the actual car. If there is none, the model illustrations published by NIO, ONVO and Firefly are used, and the actual car may differ in colour and equipment. Official model pictures: [NIO](https://www.nio.cn/), [ONVO](https://www.onvo.cn/), [Firefly](https://www.firefly.com.cn/)
- The app logo and the illustrations on the sign-in page were drawn by this project.

## Changelog

### Unreleased

- **Automatic backups can go to S3 object storage**: Alibaba Cloud OSS, Tencent Cloud COS, Cloudflare R2, MinIO and others all speak the same protocol. Enter the bucket address and an access key, and you can back up there and restore from there, alongside a folder and WebDAV. See the [configuration guide](docs/configuration.en.md#automatic-backup) for the address of each service. Alibaba Cloud, Tencent Cloud and R2 have not been tried with real accounts yet.
- **"Charging & swaps" is now the first page under Energy**: on phones the monthly breakdown comes before the list, with 3 months shown first and the rest one tap away. Swaps fully covered by benefits, vouchers or subsidies now say "Free", with the full price in small print below. Partly covered swaps still show the full price, with the amount paid in small print. Total cost and average price are unchanged: they have always used the amount paid.
- **Service orders can be searched**: look up a place or an order number, and filter by year and type. Maintenance records have their own tab. The "Swap statistics" and "Most used swap stations" cards are gone: the number of swaps, their cost and how much you saved are in the swap archive. Daily and monthly rents of flexible upgrades are now counted in orders, not days.
- **One line per swap in the swap archive**: how long the new battery was in use, how far it went, its kWh per 100 km and roughly how many kWh it holds are now written below the swap, instead of in a separate list of batteries. "Free swaps" comes before "What swaps saved you", and the card for long trips is hidden when there are none.
- **The swap archive and the charging map link to each other**: open a swap station you have used on one page and go to the same station on the other. If it isn't on the map, the page says so. On phones the list of the charging map scrolls with the page, and a station tapped on the map moves to the top.
- **"Battery & range" starts with the results**: how far a full battery takes you, how many kWh it holds and how much is lost per day while parked. Temperature and season share one chart you can switch. For cars that swap, it says whether the current battery holds more or less than earlier ones. The standard range chart is left out when the kWh of a full battery are known. The average price per kWh and the number of fast and slow charges are no longer listed on this page.
- **Service orders no longer say that a specialist is being found**: the details of a workshop visit, a car wash at home and similar orders had a "Hint" line with this message, even after the service was finished or cancelled. NIO does not update it as the service goes on, so the line is gone. The "Status" column shows the progress.
- **A month that cannot be read no longer hides the older ones**: when earlier records were imported and the report or the trips of one month were turned down, no older month was read, so "Distance driven" could stop a few months back. Now only what was turned down is skipped and tried again the next day, and the other months are imported as usual. There is nothing to do after the update; it starts within a day. This came from an ONVO owner whose car was delivered in August and who had no distance for August and September; it has not been confirmed with that account yet.
- **Mac app: the desktop widget comes in small and medium**: right-click the widget to choose. Medium puts the figures on the left and the car on the right, like the medium system widget. Small is still the default, and your choice is remembered. Several cars at once always take the medium size.
- **Mac app: the right-click menu of the menu bar icon is fully translated**: on a Mac set to Chinese, "Show Panel", "Hide Panel" and "Quit" were still in English, and two other menu items showed a stray note.
- **Go back right from a chart**: after you click a bar to open a year or a month, on the statistics overview or under "Timeline", the chart itself has a "Back" button, so you no longer have to scroll to the top of the page.
- **Battery capacity: which number to enter**: the "Usable battery capacity" setting now says to enter the usable capacity, because the nominal one makes the calculated energy use too high. No need to adjust it when a swapped battery is below 100%: energy use is based on the energy actually used. Once NIO provides a reading, that is used instead. The calculation has not changed.

### v2.19.0

- **A notification before free battery swaps expire**: if some of the free swaps for the month or year are unused, you are told once, 3 days before they expire, how many are left and on which day they end. It is sent after 9:00 Beijing time, or once the quiet hours are over. The number comes from "My benefits" (我的权益) in the NIO app and is read again before sending; if that fails, nothing is sent. Unlimited swaps are left out. It shares the "Free battery swaps" switch under "Notifications" with the one for long trips. Only for NIO accounts; 4 or 6 swaps a month have not been tried with a real account yet.
- **The 4 or 6 free swaps a month are now counted down**: "Free swaps" under Energy → Swap archive is now read from "My benefits" (我的权益) in the NIO app. Before, these swaps were not taken off the number, and there was no notification on long trips. If the car has several benefits, one that still has swaps left is shown. 4 or 6 swaps a month have not been tried with a real account yet.
- **The number left no longer goes back up when NIO cannot be read**: swaps that had already been taken off used to be added back.

### v2.18.1

- **No more "Car not locked" right after parking**: the notification now comes once the car has been parked with its doors closed, but not locked, for about 5 minutes. Locking it, opening a door or driving on in between starts the wait again. While the car stays unlocked, the notification still repeats every 6 hours. With "Record trips of all cars" turned off, the car is read less often and it comes later: by default after about 30–45 minutes during the day and 60–75 minutes at night.

### v2.18.0

- **The timeline remembers what you chose**: the period, the record type and "Only show a summary of each day" are still there when you come back from another page, and go back to the defaults once you close the page. Before, it always returned to the last 30 days with every record listed.
- **Dates on the timeline are easier to read**: the year is only written where it changes, not on every day, and days without driving no longer have a larger date than the others.
- **Geofences are on a map**: the map is next to the list, and choosing a place in one shows it in the other. The list only names the prices you entered, without rows of ¥0 and "Not set". Parking costs are grouped by month, with one row per month for rented spaces. On a phone the page went from about ten screens to one and a half.
- **Shorter geofence editor**: name, radius, electricity price and alerts come first. Time-of-use prices, parking and the rest are folded, with the current value next to the title, and the save button always stays in view. For parking you first choose no fee, monthly rent or by time, and then only see the matching fields.
- **Make a geofence right from "Places"**: open a place and choose "Make it a geofence". The position is already filled in, so you don't have to copy coordinates.
- **Charging in a geofence without a price no longer counts as free**: charging in a geofence that only had a name used to cost ¥0, which made totals too low. Now the cost is unknown, and the pages say that some charges have no cost. For places that really are free, turn on "Charging is free" in the editor. Earlier records are corrected when you update. Costs entered by hand or taken from orders stay the same.
- **"Achievements & posters" has three pages**: the year in review, the achievements and the poster each have their own page instead of sharing one. The year in review starts with the distance and now also shows trips, swaps, charging and the badges earned that year, and "Make a poster" opens the poster for the same year. The year and the styles you chose are still there when you come back from another page. On a phone, one page of about six screens became three of one and a half to two and a half.
- **Badges start with the latest one**: of those you haven't earned, only the 3 closest are listed with their progress, and the rest are folded. Milestones no longer repeat the 1st, 50th and 100th swap, which already have badges.
- **Posters name the badges you earned last**: before, they always named the last ones in the list, which could be very old.
- **No more Chinese in the assisted driving milestones**: names such as "NOP+ distance" and their units were not translated before.

### v2.17.1

- **Memory no longer keeps growing with many records**: opening pages such as statistics and places again and again used to take more and more memory. With five years of made-up data on a NAS it is now about 80 MB instead of 150 MB. Trips, places and trends also read their data a little faster.
- **Smaller downloads**: parts that were never used are gone. Features and pages are the same. The Android package is 5.2 MB instead of 5.6 MB, and the Mac packages and the Docker image are slightly smaller too.
- **Network problems say which service can't be reached**: instead of `error sending request`, the message names the address and says whether it can't be reached, doesn't answer or dropped the connection. The cause is in the log. The red message goes away by itself once new car status is read.
- **Being offline or a failed manual check-in no longer uses up the day's automatic check-ins**: pressing the button a few times while offline at night, or being offline for more than half an hour in the morning, used to stop automatic check-in for that day. Now it tries again every 30 minutes until the day ends.
- **Clearer about the daily card**: NIO sends the card itself after a check-in, and you keep it even if you don't tap to accept it. NIO Mate only collects cards that did not arrive. It also marks the day's card as seen and writes the result to the log. Whether the NIO app then stops showing it has not been confirmed.

### v2.17.0

- **MQTT and Home Assistant on one page**: Settings → Sync & settings now only has "Home Assistant", with the direct connection at the top and MQTT below, so you no longer jump between two pages. It warns you when both are on, because every car would then show up twice in Home Assistant. Your MQTT settings and key keep working.
- **Opens full screen from the iPhone Home Screen**: add the dashboard to the Home Screen in Safari, and it opens from the icon like an app, without the address bar. Before, older versions of iOS only opened it in Safari. For the steps, see [iPhone: add to Home Screen](#iphone-add-to-home-screen).
- **Your own car photos are gone**: the five photo slots are no longer in the settings, and the overview always shows the picture NIO returns for your car. Photos only looked right when the whole car was on a white background, and ordinary snapshots did not. Photos you uploaded before are not deleted. They are still in the `vehicle-photos` folder of each car in the data folder.
- **Sync & settings has been rearranged**: 8 menu items instead of 12, with the ones you use most at the top. "Vehicle API" and "Swap API" are now "Data reading", "Automatic backup" and "Local files" are "Backup & export", "Appearance" and "Cards" are "Appearance & cards", and "Map API", "Import & access" and the file locations are under "Advanced". Your settings are unchanged.
- **Settings are saved as you change them**: switches for notifications, do not disturb, trip recording and paused cars no longer need the save button at the bottom of the page. Before, changes were lost if you moved on without it. Push addresses, keys and MQTT still have a save button.
- **Shows how often data is really read**: the page used to list 900, 1800 and 3600 seconds, although with "Record trips of all cars" on it is every minute while driving and every 5 minutes otherwise. Now you see the actual interval, and the fields appear only when that switch is off, in minutes. The top of the page also shows when status and orders were last read and when they are read next.
- **Settings on phones start with a list**: each item shows how it is set, such as "16 on" or "Done today 04:00", and opens when you tap it. Every item has its own address, such as `#sync/alerts`, so reloading stays on it.

### v2.16.0

- **Updates without GitHub**: looking for a new version now asks the NIO Mate website and GitHub and uses the newer answer. The installers for Mac and Android can be downloaded from the website too. Before, only GitHub was asked, so new versions never showed up where it can't be reached.
- **The Android app updates itself**: tap the notice on the home page or the button under "Settings → App updates". The app downloads the new version and opens the system's installer for you to confirm, so there is no need to look for the package on GitHub. The content and the signature are checked after the download. This version has to be installed by hand one last time; later ones can be updated this way.
- **Small text is easier to read**: notes, chart scales and card titles are one size larger in the web version and in the window of the Mac app, and numbers are set closer together. The trip and charge lists on phones are unchanged.

### v2.15.0

- **Home Assistant without MQTT**: for the Docker version, make a key under Settings → Sync & settings → Home Assistant and enter it in the [NIO Mate integration](https://github.com/icekale/ha-nio-mate/blob/main/README.en.md) of Home Assistant. Every car then has its battery level, range, doors and windows, tyre pressure, position and picture there. The integration brings a card that looks like the widget of the Mac app. Tap it to see everything about the car. Home Assistant can only read, and NIO gets no extra requests. The Mac app still uses MQTT, and the card works there too.
- **More in MQTT**: tyre pressure and temperature, range achieved, the time the battery will be full, and the picture of the car. Icons and decimals were tidied up as well. If you are connected already, restart Home Assistant once to see the new decimals.
- **Adding an account no longer leaves the page**: in the web version, "Add account" and "Sign in again" open a window over the current page, and closing it takes you back to where you were. The Mac app does the same. Before the first sign-in, the sign-in page is unchanged.
- **"My accounts" rearranged**: wide screens have two columns, with the car brand accounts and their cars on the left and your own account and the household members on the right. "Sign out of the dashboard" moved to your own account. "Check sign-in" and "Read the cars again" are now one button, "Check sign-in and cars".
- **"Vehicle details" is now part of the overview**: most of the two pages was the same, so now there is one. Lock, doors and windows, tyre pressure, temperature, warnings and odometer are in one row, and anything that needs attention is yellow and says which door or tyre it is. Below the car name you see where it is parked and for how long, and while charging the power and when it will be full. What only the details page had is in "Full status" at the bottom of the overview. The ranges are called "CLTC" and "estimated" everywhere on the page; the two pages used to name them differently. Your own car photos are now shown in the overview.
- **The overview of the Mac app matches the web version**: it now has the parking place, the latest trip, charge or swap, this month and which car to charge, and you can switch between the two ranges. ⌘2 in the menu now opens "Full status".
- **Newer map tiles from Amap**: the old tiles stopped before 2018 and lacked Daxing Airport, the Hong Kong–Zhuhai–Macau Bridge and the roads built since. All maps now use the new ones. Text and lines are sharper on high-resolution screens, and the paler map makes tracks, stations and your car easier to see.
- **Choose "All cars" once and it stays**: with several cars, the car switcher now starts with "All cars", on computers, phones and in the Mac app. "Totals" and "Service orders" can show all cars together, and the "All N cars" button inside Totals is gone. Other pages still show the car you chose last, with "All cars" greyed out.
- **Service orders follow the chosen car**: only the orders and costs of that car are listed. Before, it was always the whole account. With "All cars", every order says which car it is for, and workshop visits of all cars are listed and can be filled in right there. Orders that name no car, or a car no longer in your accounts, are under "All cars" too.
- **Fixed: visited cities included those of other cars**: some cities under Places come from service orders, and those of other cars in the account used to count. Now only those of this car do.
- **Fixed: no service orders for some former cars**: a car that left the account before NIO Mate was installed now shows its orders.
- **A new layout for Statistics**: it opens with the last 12 months, one bar per month, with the same month last year next to it. Distance, energy cost, energy use and swaps say how they compare with a year earlier, unless the records of that time are incomplete. Click a bar to see that month on the whole page, step to the months around it, or open its trips. Charts come first, the form for fixed costs is under "View and edit", and energy costs and fixed costs have a chart each. Your choice of dates stays when you come back from another page.
- **The calendar shows which days you drove more**: it always covers the 12 months up to today, so it is no longer empty in January. Colours are based on how your days compare with each other. Before, one long trip left every other day in the palest colour. On phones the latest months are shown first.
- **Trends keep energy use, battery level, temperature and tyre pressure**: the charts of distance, charges and swaps, and energy cost were the same as under Statistics and are now only there. The data table still has the numbers of every month.
- **Checked against NIO**: a new card under Statistics compares distance, swaps and charged energy of every finished month with NIO's monthly report, and swap costs with the orders. Months that differ show by how much and why, and every month can be opened. It only compares and never changes your figures.
- **Public charging counts with what was paid**: charging paid in the NIO app now counts with the amount and place of its order. Before, only swap orders did, and charging needed a geofence price or your own entry. Charges the car shows no record of are listed as well.
- **Export all data**: Settings → Sync & settings → Local files exports every record of every car as one ZIP file, former cars included. Trips, charges and swaps, costs, parking, maintenance, orders and status readings are CSV tables, tracks are GPX files, and a text explains every column. None of it needs NIO Mate.
- **AI access**: after you create a key under Settings → Sync & settings → AI access, AI apps that support MCP, such as Claude Code, Codex and Cursor, can read your car records, so you can ask in plain words, such as "How much more energy did I use this winter than last?" Off by default and read only. Places, coordinates and notes are left out unless you allow them, and NIO Mate does the adding up, with the same totals as the Statistics page, including what swaps and petrol saved you, hard accelerations and braking, and assisted driving, for one car or all at once. What the AI reads is sent to the company that runs it
- **How much swaps saved you**: "Totals" now has "Saved on swaps", the amount covered by benefits, vouchers and subsidies. It follows the chosen period and adds up all cars when you choose them. "Swap statistics" under "Service orders" shows it too. It is left out when nothing was covered.
- **Firefly daily check-in**: once you are signed in to a Firefly account, "Automatic tasks" shows whether you have checked in today, and how many days in a row and in total. Turn on the switch there to check in automatically after 9 am every day; it is off by default. If it fails you are notified and it is tried again a few hours later. Missed days are not made up. Confirmed with a real Firefly account; it also works before your car is delivered.
- **Firefly season**: "Automatic tasks" shows the season that is on, your glow points and the tasks Firefly gives you. With "Do the browsing tasks automatically every day", articles and shop items are reported as seen with your account; nothing is liked, shared or exchanged. It is off by default, and you join the season in the Firefly app. The account we tried has no delivered car and was given no browsing tasks, so it is not confirmed yet that this earns points. If you own a Firefly, please tell us in [Issues](https://github.com/icekale/nio-mate/issues).

**Share posters** ("Statistics → Achievements & posters", for NIO, ONVO and Firefly)

- **Light trails**: every road you drove in a year, or in all years, laid over each other in one night picture. The more often a road was driven, the brighter it is. There are three colours (Firefly, Aurora and Sunset), and it can show only your home city. The picture has no map and no place names, and leaves out the last few hundred metres around the start, the end and the places you visit often. People who know the local roads may still recognize the area by its shape, so take a look before you share it.
- **My car's MBTI**: four letters worked out from your trips, with the reason for each one: how far you go, how often you go somewhere new, how smoothly you drive and how regular your departures are. It is just for fun. The dividing lines are this app's own and have not been compared with other owners.
- **Two new styles**: Night glow and Warm orange. The poster starts with the one that matches the page's skin. The pictures of a single trip or charge have them too.

**Camping log** (a new page under "Trips", for NIO, ONVO and Firefly)

- **Every time you camp or power devices is recorded**: after you turn on camping mode in the car, or power devices with a discharge adapter, the time, the place, the nights, the temperature outside, the energy used and the power given to devices are kept without you entering anything. Each record can be shared as an image, which shows the place only if you tick it.
- **How long the rest of the battery will last**: while you camp, the hours until 20% and 10% are worked out from how fast this stay uses energy, or from the average of earlier trips when it has only just begun.
- Whether camping mode is on has been kept since v2.1.0, so earlier camping shows up after the update. Power given to devices can only be added for the days whose raw readings are still there. None of this has been confirmed with real camping or a real discharge yet. If a number looks wrong, please tell us in [Issues](https://github.com/icekale/nio-mate/issues).

**Firefly cars** (none of this has been confirmed with a real Firefly owner's account or car yet; when something cannot be read, the car's status is not affected. Please tell us how it goes in [Issues](https://github.com/icekale/nio-mate/issues))

- **Official trips**: battery level at the start and end, energy use and routes are read from the trip page of the Firefly app, including earlier trips, instead of only being worked out on your device from the car's status.
- **Swap and service orders**: read from the address of the Firefly app's order page first, and from the previous address if that fails. What you paid for each swap, what was deducted and the energy added come from the order details.
- **Maintenance costs and battery rent bills**: added to "Totals" automatically, so you do not have to enter them.
- **Vehicle warnings**: warnings the car is showing, such as tyre pressure, are displayed and sent as alerts, as for NIO.
- **Swap station batteries**: open a swap station on the charging map or in the swap archive to see how many batteries it has now.

**Fixed**

- **"Battery low" can be read in the Mac app with the ONVO and Firefly colours**: the text used to be dark red and blended into the background.
- **The first day with trips no longer counts too few kilometres**: if NIO only kept the trips of the second half of that day, the distance of the first half now counts for the day and the month as well.
- **A software update no longer adds a battery swap**: in the moment the new software is in, NIO reports the same state as during a swap, so every update used to add a "swap" without an order to the swap count and the timeline. Those are removed automatically after updating. Swaps with an order are not affected.
- **Posters name the right brand**: posters for ONVO and Firefly used to say "NIO owner" too.
- **ONVO accounts could not see the batteries a swap station has now**: the address used before does not exist; the same address as for NIO is used now. Not yet confirmed with a real ONVO account.

### v2.14.0

- **The Android app shows the last known status when it can't reach the server**: while it is still connecting, or when you are out and can't reach home, you first see each car's last battery level, range, lock state and when it was read, instead of a blank page or just an error.
- **Pull down to refresh**: on a phone, pull down at the top of the home page to do the same as "Refresh status". It works in the browser too.
- **The Android app tells you about new versions**: the home page and Settings → App updates say so, with a link to the download. This and the last known status need the new Android package; pull to refresh comes with the server.
- **Android app: full-width punctuation in the server address**: the "。" and "：" of a Chinese keyboard are now accepted.
- **"Automatic tasks" rearranged**: it starts with the rewards you can collect. Those of the task centre were not counted before and are now included. The four separate task lists are one list with progress and deadlines. The sync status of the car, orders and so on is a few lines at the end.
- **"Points check-in" rearranged**: it has "Check in" at the top. The 12 switches are grouped into check-in, rewards and tasks, and mystery boxes and events, and "Saved" appears below the one you changed. If no links are entered for group chat boxes, the page says that nothing is collected. The fields for links and event ids appear once their switch is on.
- **"Stock alerts" rearranged**: it starts with whether swap and driving service vouchers are in stock and when that was last checked, and you can check right away. The sign-in is folded away once it is entered, and a failed save is shown in red.
- **Switching cars on a phone works like the NIO app**: the top shows the name of the current car. Tap it to open "Choose a car" from the bottom, with a card for each car showing its picture and battery level, and tap a card to switch. This works on every page, and you stay on the page you were on. On a computer the cars are still listed at the top.
- **Open the user guide from the app**: the footer of the web version and Settings in the Mac app now have "User guide", which opens the [feature guide](https://niomate.net/en/guide.html) on the website. "See how to set one up" on the connection page of the Android app now opens the [installation guide](https://niomate.net/en/install.html#nas) on the website instead of GitHub.
- **ONVO battery swaps paid with a voucher show what you paid**: they used to count at the full price. Now you see the amount paid, the full price and how it was covered, and earlier orders are read again. ONVO maintenance costs are read as well. Neither has been checked with a real ONVO account yet, so please report anything that looks wrong.
- **Finished maintenance no longer stays at its first status**: open maintenance orders are checked once a day, and those that are done or cancelled are corrected. Orders further down the list that finish later are updated too, for both NIO and ONVO.
- **Choose the brand first when signing in on a Mac**: the sign-in page no longer starts with NIO selected. Choose NIO, ONVO or Firefly, then enter your phone number. The same number can be used with all three brands, so ONVO and Firefly owners who missed the choice ended up in a NIO account. The car on the page follows the brand, and the separate sign-in window is now just titled "Sign in".

### v2.13.0

- **English**: the web version, the Mac app, the Android app, the website and the documentation are available in English. The pages of the app follow the language of the browser or system, and you can choose one yourself under Settings → Sync & settings → Appearance & photos. Notifications, pushes, the monthly report and Home Assistant entity names stay in Chinese in the Docker version until you choose English under Notifications or set `NIO_LANG=en`. The Mac app follows the system. Car and place names, notes, task names and announcements from NIO are shown as they are. Release notes now come in English as well.

### v2.12.4

- **The Mac app supports Intel**: there is a separate package for Intel Macs, with `intel` in its file name. The one for Apple silicon is still `arm64`. Settings → App updates offers the package that fits the chip of your Mac.
- **The Docker image is also on Docker Hub**: if `ghcr.io` can't be reached, use `icekale/nio-mate:latest`. It is the same image.
- **Mac app: system widgets**: search for NIO Mate in the widget gallery of macOS and drag it to the desktop or Notification Center. Size and alignment match Weather, Calendar and other widgets. "Vehicle status" comes in small and medium, and you can fix it to one car with the right-click menu. "All cars" shows up to 3 cars at once. The previous desktop widget still works as before.
- **The surprise shop is only visited when that is certain to be missing**: "Complete the extras of the rewards square every day" used to take "could not be read" for "not done yet". It reported a visit every half hour, and when NIO answered that today's visit was already counted, it also called an API that might use up a make-up card. A visit is now only reported when NIO says clearly that today's is missing, at most 3 times a day and at least 3 hours apart. It only says "done" once NIO counts it, and that API is no longer used. Daily cards are now all collected by the daily check-in, including those of check-ins on the phone.
- **Rewards of rewards centre tasks are shown and collected**: a completed task in the rewards centre with a reward used to be neither shown nor collected automatically. It is now listed under "Rewards ready to collect" and collected together with the others when automatic collecting is on. If the reward is a mystery box that could not be opened at that moment, it is tried again for 7 days and only given up when the event is over.
- **Refused reward requests are not sent over and over**: expired browsing tasks and group box links used to be tried 48 times a day, some with a push every time. They are now tried again after 6 hours. For browsing and sharing tasks that NIO never counts, the time doubles each time, up to once every 7 days. The same problem is only pushed once, and the page shows the reason while waiting. Posters that have to be shared 3 times are shared in 3 steps, and sharing once no longer counts as done. The new intervals have not been checked with a real account yet. The log under "Automatic tasks" shows what really happened.
- **The rewards page says when its content is from the previous check**: when a whole check failed, the page used to say nothing. When only part of it could not be read, that part was empty and exchange cards showed 0. The page now says that it could not be read and keeps the previous content. A restart in the middle of a check no longer forgets what was collected or opened.
- **Stock alerts only sound once when an item is back in stock**: every sale used to trigger another alert while the item was in stock. You are now only notified when it changes from out of stock to in stock, and changing the product link starts over. Stock alerts of the Docker version now also reach connected Mac and phone apps.
- **Red messages disappear once reading works again**: when one update in the background failed, the message on pages such as "Totals", "Timeline" and "Vehicle details" used to stay, even after later updates worked. It is now removed as soon as new content is read. When "Service orders" can't be read, the page gives the reason instead of looking as if there were no orders, and when only the maintenance records are missing, the orders are shown as usual.
- **The sign-in page finds the records of earlier accounts**: when an account you signed out of or removed still has records, the sign-in page was meant to show "View the records of earlier accounts", but it never appeared.
- **Smaller log, less traffic**: every new log line used to rewrite the whole file, and more than 80% of it was the original content returned by NIO. Only the last 5 original responses of each task are kept now, everything else stays as before. "Automatic tasks" updates every 20 seconds instead of every 4, and no longer fetches the whole log each time.
- **Clearer messages**: when the server can't be reached, the page says so in plain words instead of `Failed to fetch`, and notes that only matter for development are gone. If the verification widget fails to load, clicking again loads it again.
- **The review of the year starts with last year in January**: when the year has just begun, last year is the one to look back on. You can still change the year, and if there are no records for last year, this year is shown.

### v2.12.3

- **Report a problem from the settings**: "Report a problem" at the end of Settings opens the [feedback page](https://niomate.net/en/feedback.html) of the website. You need neither a sign-in nor a GitHub account. The installation type and version number are filled in, and you write the rest yourself. No logs or vehicle data are uploaded automatically.
- **Merged trips now follow NIO's original trips**: they used to be split where the car stood for more than 30 minutes. With a swap or a break shorter than that, several parts became one, distance after midnight counted towards the day before, and the "longest day" was still too high. Every part listed under "View original trips" in the NIO app is now used directly, with its time, distance and place names from NIO. Only the energy of each part is estimated from the route. Everything is recalculated after the update without another import, including sold cars and unlinked accounts. Trips for which NIO gives no original trips are still split by parking time ([#233](https://github.com/icekale/nio-mate/issues/233)).

### v2.12.2

- **Mac app: switching cars no longer changes the wrong one**: when you switched cars directly on pages such as "Appearance & photos" or "Journeys", or from the menu bar, the page still showed the previous car. Removing a photo or saving a journey at that moment changed the new car instead, and its own journeys were replaced. The page is now read again from the start, and what is saved states which car it belongs to. The web version never had this problem.
- **Swap orders are no longer missed**: when several tasks wrote to the database at the same time, sometimes none of the new swap orders were recorded, and the log said nothing about it. Each task now waits for the previous one to finish writing. If writing really fails, the log says so.
- **Opening mystery boxes automatically: prizes that were not received are collected later**: if the network failed while collecting a prize after the box had been opened, the prize used to be lost. It is now remembered and collected again every 6 hours, up to 4 times. If that still fails, you get a notification asking you to check in the NIO app whether it arrived.
- **Half-filled forms are no longer lost**: unsaved changes under "Vehicle & battery" used to disappear when a new vehicle status came in. When pages such as "Charging plan", "Journeys" and "Swap archive" failed to refresh once, the whole page was replaced by an error message and everything you had entered or selected was gone. All of it now stays, with only a note at the top that the refresh failed.
- **A journey or fixed cost you just saved is no longer deleted by the next save**: if saving worked but reading it again failed, adding another entry used to delete the one before. "Journeys" also no longer shows the map of the previous journey when a route could not be read.
- **Docker version without an owner account: a stricter check that it is this machine**: another device only had to claim that it was accessing `localhost` to see all records. The connection now also has to come from the machine it is deployed on, and connections through a reverse proxy don't count. If you already have a password, nothing changes. If the port is open to other devices and there is no account yet, please [create one](docs/configuration.en.md#owner-account) soon: Docker Desktop and OrbStack can't tell where a connection comes from, and in other environments, connections over IPv6 or through a reverse proxy that adds no headers can't be told apart either.
- **Administrators among the household members can no longer use automatic backup**: a backup contains the sign-ins of all accounts, and restoring one replaces everything, so only the owner of the dashboard can use it. When adding a household member, it is also no longer possible to guess the owner's password by trying passwords until the message says it can't be the same as an administrator's.
- **Android app: no new sign-in after changing the password**: when you changed the access password in the app, the new sign-in was sometimes not stored, so the app asked for the password the next time and the widget stopped updating. It is now stored when you leave the app.
- **Android app: no more endless blank page when it can't connect**: when the server doesn't answer, the app first shows that it is connecting, and after 15 seconds it explains the reason and lets you retry. With remote access it waits up to 35 seconds. Expired or untrusted certificates are also explained, where there used to be only a blank page.
- **Android app: back to where you were after switching apps**: if you go to another app to copy something while entering an address or setting up remote access, and return through the icon, what you entered is still there. If the system closed the app in the background, it opens on the page you were viewing. Rotating the phone while connecting to a server no longer loses the result.
- **Android app: the notification permission is asked until you answer**: on the first connection, the window asking for the notification permission sometimes disappeared right away and never came back, so notifications never arrived. After the update you are asked again, and not any more once you have chosen.
- **Android app: says when the web component is too old**: with Android System WebView below version 93, the app used to stay on "Reading the car…". It now asks you to update it.
- **Android app: background updates use less memory**: the update of widget and notifications every 15 minutes no longer loads the whole web component and uses about 40% less memory. After changing the server, the widget also no longer shows the car of the old one.
- **Pages left open can be reloaded after a server update**: they used to ask you to refresh, but the phone app has no way to do that. There is now a "Reload" button next to the message.

### v2.12.1

- **The timeline includes earlier distance**: NIO only provides single trips for about three years. Before that there is only the distance of each day. "Timeline" used to leave this part out, so its total was lower than under "Statistics", the bars of the early years were 0, and days with a swap were shown as days without driving. The totals, the bar chart and the heading of each day now include it and state how many kilometres have no single trips. "Trip log" also states this next to its total.

### v2.12.0

- **New vehicle details page**: the top view at the top is replaced by the picture NIO returns for your car, with the colour and wheels of the actual car. Below it, one row shows the lock, doors and windows, tyre pressure, temperature and warnings, with anything unlocked, left open or with the wrong tyre pressure in yellow. The 21 cards have become 6: battery and charging, body, tyres, cabin, latest trip, and software and maintenance, each with a direct link to the matching page. Charging current, part numbers and the other readings open with "Show all data". On a phone the page is less than half as long as before. If you uploaded car photos, they are shown here instead of NIO's picture, and you can drag left or right to change the angle. "Compact view" has also lost the top view, and "Classic list" still shows all cards directly.
- **Software versions count from the day they were installed**: as soon as NIO started to download a new version, the app said the car had changed to it, although the car still ran the old version and needed several hours to almost a day to finish. "Current version" is now the one the car is using. A version that is not installed yet is shown separately as downloading, waiting to install or installing, with its progress. The dates, days in use and energy use before and after the update on the "Software updates" page also follow the installation time. Records of the last 90 days are corrected automatically after the update. Older raw vehicle status has already been archived and stays as it is. The old remark that the car was up to date had no basis, because NIO does not provide this information, and has been removed. The software version in MQTT is corrected in the same way, and there is a new field for the new version, `fota.new_version`.
- **Swap stations list batteries of all types**: when you open a swap station, you now see how many batteries of the other types there are and how many are available, including the 60 and 85 kWh batteries of ONVO, in addition to those that fit this car. This applies to both the charging map and the swap archive. Only those that fit this car used to be listed.
- **Charging stations mention a swap station nearby**: when you open a charging station in the charging map and there is a swap station within 300 metres, an extra line says "Swap station next to it". Click it to go to that station and see its batteries. At highway service areas, only stations in the same direction are mentioned.
- **More tasks under Rewards**: Rewards → Automatic tasks now also shows the number of exchange cards, the progress of rewards square tasks and the tasks in progress in the rewards centre. This only reads data, and no switch has to be on.
- **Completes poster and page view tasks automatically**: the existing switch for browsing tasks under Rewards → Points check-in only covered articles and videos. It now also accepts the tasks of the rewards centre for sharing posters and viewing campaign pages and then reports them to NIO as completed, with up to 2 attempts per task. Posters are only reported, not actually shared. If this switch was already on, these two kinds start automatically after the update. Turn it off first if you don't want that. Tasks that require real charging, a battery upgrade or scanning a code in a store are not done for you.
- **Daily visit to the surprise shop**: there is a new switch under Rewards → Points check-in, off by default. When on, it completes the daily visit to the surprise shop, collects this month's daily cards that were missed and confirms reward pop-ups.
- **Several corrections in the vehicle details**: the cabin temperature no longer shows a long row of decimals. Mirrors are shown as unfolded or folded instead of a status code. The mode for leaving the car is shown as on or off and no longer looks like a switch you can press. "Maximum charging SOC" is now "Charge limit", the limit that actually applies. After hiding a card you can undo it right away, and a note says where to bring it back later.
- **Buttons on cards no longer cover the tags**: when you point at a card under "Service orders" or "Vehicle details", the buttons for hiding and sorting are placed to the left of the tag in the top right corner. They used to cover the tag and leave only half of it visible, for example the number of completed swaps in "Swap statistics".

### v2.11.0

- **Charging map**: a new page under Energy. When you open it, you see the swap stations and NIO charging stations near the car. You can also move the map or search for a place to look elsewhere, and add charging stations of other brands when needed. Stations under maintenance or closed are grey, and swap stations you have visited show how often. Opening a swap station shows its address, how many batteries fit this car right now and how many cars are waiting, and you can open it in Amap. Until now you could only see stations where you had swapped before.
- **Long trip planner**: enter a start and destination in the "Charging map", and NIO plans where to swap or charge on the way. You see the battery level on arrival at each station, the total time and the tolls, and can compare several routes. The energy use is filled in from your recent trips and can be changed. NIO always assumes a battery level of 80% at departure, and this can't be changed to the car's current level.
- **Collects the daily card after checking in**: with automatic check-in on, the daily card of the day is collected right after the check-in, so you no longer have to do it in the NIO app. Cards of earlier days still shown as uncollected on the check-in page are collected too. Make-up cards are not used. If collecting fails, it is tried again by itself and does not affect the check-in.
- **New Charging & swaps page**: it works like the trip log. The list is grouped by month, with the number of sessions, the energy and the cost of each month. You can search by place or note, and choose the last 7 days, the last 30 days, this year or your own dates. A choice applies right away, and the totals above change with it. Power, battery level, voltage and current share one time axis, so pointing at one spot shows the readings of that moment. Cost and notes are entered in one place, and unsaved text stays after a status update or after looking at another record. On a phone, tapping a record opens it full screen, and going back returns to the same place in the list.
- **New trip log**: the list is grouped by day, with the number of drives and the distance of each day, and each entry is titled "Start → End". The filters are reduced to one row, with distance, speed, energy use and the category rules under "More". The map can be dragged and zoomed. Speed, power, altitude and battery level share one time axis: point at the curve or the route, and the position and readings of the same moment are marked on the other. Notes and category have moved to the top of the details. On a computer, the up and down arrow keys change the trip. On a phone, tapping a trip opens it full screen, with links to the previous and next trip, and going back returns to the same place in the list.
- **Several pages work better on a phone**: "Service orders" used to squeeze five columns together, with one character of the place per line. Each order now takes two lines, and details can also be opened with the keyboard. The daily paths in the "Trip map" only list days with driving. "Journeys" first lists the latest 8 and opens the rest with "All".
- **Records stay with the car**: when a car is transferred to the account of a family member, its earlier trips, costs and places continue instead of starting from 0. If several accounts have the same car and one sign-in expires, another account goes on reading. Records that were already split in two before are not merged. Deleting the records of an earlier account does not affect cars that another account is using.
- **"My accounts" is now one page**: your own account, the car brand accounts, former cars and household members used to be split between a pop-up and the household members tab. They are now all under **Settings → My accounts**, with the cars listed below each account. "My accounts" in the top right corner of the web version opens this page directly. The old pop-up and the household members tab are gone.
- **Signing in again states which account it is for**: if you enter the phone number of another account, you are told, and no extra account is added silently. To add another account, use "Add account".
- **Estimated charging is no longer counted as sessions**: charging from before the installation is estimated from the battery levels of the trips before and after. The total energy is reliable, but the number of sessions is not: several can be merged into one, and each car charges a different amount each time. "Statistics", "Trends", "Charging & swaps", the driving calendar, the timeline, journeys, the monthly report and posters now only state about how many kWh were charged in total, and "Charges and swaps" only contains charges and swaps recorded by the app. Costs are still estimated from geofence prices.
- **"All cars" states which cars are extra**: the top bar could show only two cars while the statistics said "All 3 cars", without explaining the third. The button now says how many cars are not in an account, and a list below shows their number of swaps, distance and dates, so that you can tell whether it is a former car or someone else's car that swapped with your account. For each one you can click "Leave out of totals", and the table of swap savings and the monthly driving report then leave it out as well. Its records are not deleted, and you can change this back at any time.
- **Fixed: "Petrol money saved" left out some distance**: for the earliest period, NIO only gives the distance of each day and no single trips. It was included in "Distance driven" but not in the petrol money saved, so the two did not match. Both now include it, with a note that there are no charging records for that time. With all cars selected, the distance of each car is listed, and cars that could not be included are named.
- **Fixed: unsaved notes were lost**: when you wrote a note for a trip and clicked elsewhere before saving, the next status update cleared it. The text now stays after a status update or after looking at another trip and coming back. Remember to save before leaving the page. On phones with reduced motion turned on, tapping an energy record only scrolled half a screen, which is fixed as well.
- **Fixed: "Average per day" and "Per year" were too high for several cars together**: with all cars selected under "Statistics", the averages of the cars used to be added up, so two cars driven one after the other counted as if both had been driven all the time. Now the total distance is divided by the days from the first trip until today, which matches the distance per year above. The numbers for a single car are unchanged.

### v2.10.0

- **Trips joined in the NIO app are counted by day**: when the trips of several days were joined into one, all of the distance used to count for the day of departure, and the longest day could show several thousand kilometres. Such trips are now split at stops of 30 minutes or more. The distance per day and month, personal records, badges, milestones, the year in review and journeys all count each part, and the overall energy use is no longer too low. The trip list still shows one entry, marked "Joined trip", and opening it shows each part. After the update everything is recalculated automatically without a new import, so these numbers will change. The distance and energy use of each part are estimated from the route, and the totals match NIO. Places where you stopped on the way also appear under "Places". After you click "Look up … place names" there, the cities on the way count towards the cities visited, the year in review and journeys ([#233](https://github.com/icekale/nio-mate/issues/233)).
- **New sign-in page**: the page for the access password now shows a full-width illustration of a mountain road with a single password field, and the help for a forgotten password only opens when clicked. The page for creating the account has the same illustration. It was drawn wider on both sides, so it is no longer enlarged and cropped on wide screens. On the page for connecting a car brand account, the illustration is lower on phones, so you can see the entry for restoring an automatic backup without scrolling. When you choose ONVO or Firefly, illustration and colours change right away. With the system set to dark, these pages are dark too.
- **Create your own account**: the Docker version asks you to create an account when you first open it, so you don't have to set a password when deploying. After that you sign in to your NIO, ONVO or Firefly account. Name and password can be changed under **Settings → Household members**. If you set `NIO_WEB_PASSWORD` before, it automatically becomes the password of the account, and devices that are signed in stay signed in. If you never set it, the dashboard works on the machine itself as before. If you forget the password, set a different `NIO_WEB_PASSWORD` and create the container again. Nothing changes in the Mac app.
- **"Sign out" is now "Unlink"**: if you no longer want to read from a NIO, ONVO or Firefly account, unlinking it deletes the saved sign-in and stops updates, while the cars and their records stay available. Signing in to the same account again continues the records. Until now, the records could no longer be seen after signing out. After unlinking you can also choose "Remove from list", which hides the account without deleting anything.
- **Records of earlier accounts**: the records of accounts you signed out of or removed always stayed on your machine, but there was no place to see them. "My accounts" and the sign-in page now have "Records of earlier accounts", which lists the cars, the number of trips and the period of each account. You can show them again without signing in, or delete everything, including trips, orders, vehicle status, check-ins and car photos. Deleting can't be undone, and backups made before still contain them.
- **Settings no longer depend on the account**: settings such as notifications, pushes, MQTT and reading intervals belong to you and remain when you sign in with another account. They are moved automatically after the update. The switches for automatic check-in and collecting rewards are still separate for each account.
- **"Visitors" are now called "household members"**: existing names, passwords and permissions stay the same.
- **Automatic backup**: every day, all data is backed up in encrypted form to another disk, a NAS folder, WebDAV (Jianguoyun, Synology, Alist and others) or S3 object storage (Alibaba Cloud OSS, Tencent Cloud COS, R2, MinIO and others). The latest 30 backups are kept in each place, and you are notified after a full day without success. After changing machines or reinstalling, choose to restore an automatic backup on the sign-in page. Accounts, cars, records and settings all come back without signing in again, and the Docker version and the Mac app can restore each other's backups. Turn it on under **Settings → Sync & settings → Automatic backup**. See the [configuration guide](docs/configuration.en.md#automatic-backup).
- **Cars you have sold can be backed up too**: open the former car under "My accounts" and export it from its page. After changing computers or reinstalling, restore it, and it is again listed among the former cars. Exported backups now also contain the original trip data returned by NIO: NIO no longer provides it once the car is sold, and it can't be read again if lost. Old backups can still be restored.
- **Records stay available when a sign-in expires**: after a sign-in expired, there used to be nothing but the sign-in page, and you had to sign in again to see your own trips and costs. Everything now opens as usual, marked "No longer updated", with a link to sign in again next to it. The same applies to the Mac app, the menu bar panel and the Android widget.
- **Docker warns when `/data` is not mounted**: if `/data` was left out when the container was started, updating or removing the container loses all records, and everything has to be imported again. The sign-in page, the home page and "App updates" now show a message and explain how to move existing records out of the container.
- **Former cars**: a car that was sold or replaced and has disappeared from the account moves to the former cars under "My accounts" and keeps its name, model and picture. Trips, routes, journeys, charging and swaps, statistics and the year in review stay available. Its status is no longer read, and it sends no notifications. You can rename or hide it. NIO stops providing the trips of a car once it leaves the account, so the app has to be installed and the import finished before you change cars. For cars replaced earlier, there are only records of orders, swaps and battery rent, and you enter the name yourself.
- **Statistics open faster**: the trips of each car used to be read from the start four times, and are now read once, so even several years of records take no longer to open. The results are the same as before.
- **Smaller Mac app**: the background service and the interface are now one program file, and the app went from about 20 MB to 18 MB. The two still run separately, and the background service restarts automatically after an error.
- **Journeys no longer have to be filled in**: an outing with a night away from home and more than 150 kilometres automatically becomes a journey. It is named after the place where you stayed the most nights, and the cities on the way, where each leg ended, temperature, distance, charging and swaps are filled in from NIO's trip records. Click "Edit" if you want to change the name or dates or write a note. What you change takes priority.
- **More precise start and destination**: trips recorded by the app itself now also show the place names given by NIO, such as residential areas, shopping centres and service areas. Until now there were only street names.
- **Daily summaries and charts in the timeline**: the card of each record stays as it was. The heading of each day now has a sentence that says where you went, when you set off and when you finally parked, how many times you drove and where you charged or swapped. Below it, a horizontal bar shows when the car was driving, charging or swapping, or parked during the 24 hours, and you can open the battery curve of the day. Several days without driving are shown in one line, and you can also show only the daily summaries. At the top of the page are the distance, driving time and energy cost of the period, compared with the period before. Click the bar chart to jump to a day or open a month.
- **Map and list are linked in "Places"**: when you click a place or route on the map, the list shows its details. When you click the list, the map moves there and marks the related routes. Routes follow the actual path instead of a straight line. The map shows only the area you visit often by default and can be switched to everything. Places can be searched, and those visited only once are collapsed at first. The dates of the first and last visit now include the year.
- **How much swaps saved you**: Energy → Swap archive shows the total full price of your swaps, the money saved and what you paid. The savings are divided into owner benefits and into coupons and subsidies. With several cars there is also a total, including cars that are no longer in the car list.
- **Energy records show the full price of swaps**: for swaps covered by a benefit, coupon or charging subsidy, the list and details on the "Charging & swaps" page show the full price of the order, as in the NIO app, with the amount covered and the amount paid. Total cost, average price and monthly statistics still only count what was paid ([#201](https://github.com/icekale/nio-mate/issues/201)).
- **Swap energy now comes from NIO's orders**: some swaps used to show 0 kWh under "Charging & swaps" or did not match the "Swap archive". Both now use the same readings. The energy gained is taken from NIO's order first. If it is missing, it is estimated from trips or the vehicle status, with the source stated. If it can't be confirmed, the level is shown as unknown. The average price per kWh now includes swaps as well. Earlier swap orders are read again automatically ([#231](https://github.com/icekale/nio-mate/issues/231), [#232](https://github.com/icekale/nio-mate/issues/232)).
- **Daily scratch card of ONVO**: after you sign in to an ONVO account, Rewards → Automatic tasks shows whether today's "Daily card" in the ONVO app has been scratched, how many days in a row, and the latest prizes. Scratching the card counts as the check-in of ONVO. You can turn on automatic scratching, which scratches once a day after 9 am and collects points and charging subsidies directly. If it is refused, it is not tried again that day, and you are notified to scratch the card in the app ([#204](https://github.com/icekale/nio-mate/issues/204)).
- **Collects ONVO rewards automatically**: when turned on, rewards that are ready to collect in the rewards centre are collected automatically. This has not been tested with a real reward yet. Both switches are off by default, are set separately for each ONVO account and are independent of the NIO switches.
- **Fixed: swaps recorded as charging**: a swap close to home was sometimes recorded as charging at home, with the wrong number of sessions, energy and cost. The stop with the swap is now found from the change in battery level, and the energy gained by the swap is no longer added to the charging after you get home. When a swap may have been missed, the orders are read right away instead of the next day ([#212](https://github.com/icekale/nio-mate/issues/212)).

### v2.9.1

- **Recognizes free swaps automatically**: the amount paid is read from each swap order. Amounts covered by benefits such as lifetime free swaps, by charging subsidies or by coupons are not counted as costs but as money saved. Until now only the benefit for swaps away from home was recognized, and all others counted at full price. Earlier records are corrected automatically after the update, except where you changed the cost yourself ([#201](https://github.com/icekale/nio-mate/issues/201)).
- **The number of free swaps no longer has to be entered**: lifetime free swaps are shown as unlimited, other benefits are shown as listed in the NIO app, and entering them by hand has been removed.
- **Trip and energy lists scroll in their own frame**: the page no longer grows longer with more records. Scroll down and the list continues by itself, without clicking to show more. Clicking a record takes you directly to its details, and a status update keeps your place instead of jumping back to the top ([#203](https://github.com/icekale/nio-mate/issues/203)).
- **ONVO reward tasks**: after you sign in to an ONVO account, Rewards → Automatic tasks lists the tasks in the rewards centre of the ONVO app that are in progress, ready to collect or recently ended, updated every 30 minutes. They are only read. Tasks are not accepted, rewards not collected and draws not made for you, and you still do this in the ONVO app. If you are also signed in to NIO, you can switch accounts at the top of the page ([#204](https://github.com/icekale/nio-mate/issues/204)).

### v2.9.0

**Trips, charging and swaps**

- **NOP+ in the trip details**: shows how many kilometres of the trip were driven with NOP+, the share, how much on highways and in the city, how long it took, and whether NIO recorded the trip as without takeovers and without hard braking. The route map can be coloured by assisted driving, so you can see where NOP+ was used. Earlier trips have this too and don't need to be read again.
- **Does NOP+ save energy**: "Battery & range" compares the energy use with NOP+ and when you drive yourself on the same stretch of road, in the same direction and at a similar speed. If the difference is not clear, it says so. It is not shown if the distance driven both ways is too short.
- **Free swaps left**: Energy → Swap archive shows how many free swaps were used in the current period, how many are left and when they expire, and how much you paid yourself at city stations. The numbers are read daily from the benefits in the NIO app. If NIO doesn't list them, you can enter them yourself per year, per month or as unlimited. Free swaps used with more than half the battery left are listed. On a long trip, when the battery drops below 40%, you are told once how many are left. You can turn this off under "Notifications".
- **More notifications**: when the car has been parked for 7 days in a row, when the 12 V battery is below 60%, and 30 and 7 days before the insurance expires. Change the number of days and the battery level under "Charging plan". The insurance has to be entered in the fixed costs under "Statistics" first and updated after renewal. Each type can be turned off on its own under "Notifications".

**ONVO** (none of the following has been confirmed with an actual ONVO car yet. If something can't be read, battery level, range and position are not affected. Reports of how it works are welcome in [Issues](https://github.com/icekale/nio-mate/issues))

- **More vehicle status**: tyre pressure, windows, seat heating, software updates, maintenance, 12 V battery and more. If ONVO refuses, it automatically goes back to the 8 items it could read before.
- **Vehicle warnings**: warnings shown in the car (such as tyre pressure) are displayed and sent as notifications, as with NIO.
- **Official trips**: battery level at start and destination, energy use, route, hard acceleration and more, no longer only estimated locally from the vehicle status.
- **Swap and service orders**: read from the address of the order page in the ONVO app first, and from the original address if that fails.
- **Battery rent bills**: the monthly rent is entered automatically in the fixed costs under "Statistics".
- **Batteries at swap stations**: open a swap station you have visited in the "Swap archive" to see how many batteries it has right now.

**Fixed**

- With several accounts signed in, if the swap orders of two accounts were read at the same moment, one of them was missed until the next time.
- If NIO's list of cars happened to lack a car or was empty, the app immediately forgot the selected car and stopped recording. A car is now only removed after it has been missing for a full day.
- Backups over 64 MB could not be restored. The limit is now 256 MB, and the reason is stated when it is exceeded. Exports also no longer leave out files over 20 MB.
- When the Mac app was force quit, the background program kept running. It now quits within a few seconds.

### v2.8.1

- **Fixed: ONVO cars could not be read**: if the sign-in worked but a system parameter error asked you to sign out and try again, and neither the list of cars nor the vehicle status could be read, both work after the update without signing in again. Thanks to an L80 owner who found the cause and tried it with the actual car ([#181](https://github.com/icekale/nio-mate/issues/181)).
- **New functions no longer need all trips to be read again**: every trip returned by NIO is now stored completely on your machine (about 15 MB for several thousand trips). Later versions read them from there, and old trips that NIO deletes remain. After the update they are read one last time in the background, which takes about 4 hours and doesn't affect the pages. If you quit the Mac app, it continues the next time you open it. Exported backup files don't contain this part.
- **Power and altitude curves soon after driving**: the trip is fetched about 15 minutes after parking. This used to take up to 6 hours.
- **Temperatures of earlier trips appear sooner**: they are looked up as soon as the route is known, without waiting for all trips to be read again.
- **Fixed: some trips had no curves**: NIO occasionally leaves out the track of a trip. It used to be treated as missing for good, and is now read again after a day.

### v2.8.0

After the update, earlier trips are read again in the background, which takes about an hour for several thousand trips. Keep the Mac app open during this time. With the Docker version there is nothing to do.

- **Several accounts and brands at the same time**: you can sign in to NIO, ONVO and Firefly together, and to the accounts of family members. All cars are in one list. Each car is read with the sign-in of its own account, and all are recorded at the same time. Each account can be named, checked and signed out on its own, and if one sign-in expires, the other cars are not affected. A car that two accounts can see is only shown and recorded once, under the account that was added first.
- **Switch the range on the home page**: click the range on the home page of the web version to switch between the CLTC range and the estimated range. The other one is shown below under "Battery & range". Each device remembers its own choice.
- **Raw vehicle status is no longer discarded**: of the full content of each reading, only one per day used to be kept after 7 days, and it was deleted after 90 days. It is now compressed and kept for good, about 20 MB a year for three cars, and is also included in exported backups. Records such as trips, charging and battery level were always kept.
- **Choose the brand when signing in**: you no longer need to set `NIO_BRAND`, and the Mac app can now sign in to ONVO and Firefly too. An account with only an order and no delivered car yet says that the car appears automatically after delivery.
- **Each device shows its own car**: switching cars in the web version no longer affects other devices.
- **Automatic check-in, collecting rewards and opening mystery boxes are set per account**: everything is off for a newly added account. All other settings are shared by all accounts.
- **Visitors and permissions**: in the Docker version you can give each person their own password and tick the cars they can see. There are four levels: status only, view everything, operate and administrator. The server refuses anything a person has no permission for, and notifications follow the permissions too. Without visitors, everything works as before.
- **Check-in and rewards by account**: with more than one NIO account, you can switch accounts under Rewards. The menu bar panel has one line per account, and pushes about check-ins, rewards and the monthly report state the account.
- **Android app**: you can install the Docker version as a phone app that stays signed in, and the back button, choosing photos and saving backups and pictures all work. Notifications from the server appear as system notifications, and the home screen widget shows the battery level, range and lock. Both are updated about every 15 minutes. Tailscale is built in, so you can reach your server at home from outside without taking up the system VPN. From this version on, the package is available in Releases.
- **Finds the server automatically**: when connecting to a server, the Android app and the Mac app can search the local network for the Docker version, so you don't have to remember the address. The server needs no update or change of settings, but it needs an access password and the default port 17861.
- **Access from outside with Cloudflare Tunnel**: there are new [setup instructions](https://github.com/icekale/nio-mate/blob/main/README.en.md#remote-access). You can enter a public address in the Android app, which uses the local network at home and switches automatically when you are out. When people sign in through the tunnel, someone entering a wrong password no longer affects others.
- **Earlier trips have routes**: the start, destination and route of trips from about the last three years are added from NIO and only stored on your own devices. Trip details have a map and a speed curve and can be exported as GPX. All routes, places visited, regular places, regular routes, journey maps and automatic categories include earlier trips. After the update they are read again in the background, which takes about half an hour to an hour for several thousand trips. Until this is finished, the number of places keeps growing.
- **More accurate real range**: the range when full is now estimated from all trips of the last 30 days, including those the app did not record, so it is available from the start. The range when full for each season of the last year is new.
- **Earlier trips have temperatures**: NIO does not keep earlier temperatures, so they are filled in from the local weather history. "Battery & range" lists the range when full by temperature for the last year, the outside temperature in the trends goes back to the earliest trip, and the coldest trip in the achievements includes earlier ones. This is completed automatically in the background after the update. Only positions to about 10 km and the month are sent, and you can turn the automatic lookup off under "Map API".
- **Earlier charging has places and costs**: for charging estimated from the trips before and after, the place is the destination of the trip before. In a geofence with an electricity price, the cost is estimated from that price, and you can change it to the actual amount if it is wrong. The cost review, petrol money saved, energy cost per km and comparisons with the same period all include it. If the electricity price was different then, add a version with the old price under "Time-of-use prices" of the geofence, and the costs are recalculated.
- **The timeline and battery curve go further back**: "Timeline" now contains trips and parking of about the last three years, with the place and battery drain of each stop. The battery level in the trends also goes back to the earliest trip. "Time at each battery level" now covers the last 90 days.
- **Speed, power and altitude curves in the trip details**: taken from NIO's trip records, with a point about every 10 seconds, for earlier trips too. The speed distribution and route colours use the actual speed, the top speed is stated, and exported GPX files contain the altitude. Altitude is estimated from terrain data. After the update, trips are read again in the background, which takes about an hour for several thousand trips.
- **The trip log can be filtered and paged**: find trips by place name or note, distance, average speed and energy use per 100 km. The total distance and average energy use of the matches are shown. The list is no longer limited to the latest 200, and "Export CSV" exports everything that matches the filter.
- **Custom dates in the statistics**: "Statistics" now has "Custom dates". The charts are by day for up to one month, by month for up to two years and by year beyond that. The last 7 days, the last 30 days and custom dates now also have parking fees, overall energy use and driving habits, except for monthly parking rent.
- **Energy use and time shares of journeys**: shows the driving energy use of the whole journey and how the time from departure to the final arrival is divided between driving, charging and swaps, and parking.
- **Dates of city visits**: "Places" lists the first and last day you visited each city.
- **Energy records can be exported as CSV**: the "Charging & swaps" page exports all charges and swaps of the selected type and period and states whether the cost comes from an order, was entered by hand or is estimated.
- **Charge cycles**: "Battery & range" shows how many kWh were charged and how many full charges that equals. For cars that have swapped batteries, this only counts from when the current battery was fitted.
- **Assisted driving**: "Statistics" shows how many kilometres it was used for, the share of the total distance, NOP+ on highways and in the city, and the number of automatic parkings and trips without takeover. "Achievements & posters" shows the streak in days and the distance to the next milestone. The data comes from NIO, is updated the next day, and earlier data is added after the update. If you have a streak of 2 days or more, drove today and have not used NOP+ yet, you get one notification in the evening. You can turn it off under "Notifications".
- **Driving habits**: "Statistics" shows the number of hard accelerations, hard brakings and sharp turns per 100 km and how they change by month.
- **Complete milestones**: every 10,000 km passed before the installation now has a date too.
- **Year in review**: "Achievements & posters" shows the distance, the month with the most driving, the longest trip, cities visited, energy use, battery changes and battery drain while parked for each year, and the poster now includes the distance per month. Posters don't contain places.
- **ONVO and Firefly models**: the car drawings of the L60, L80, L90 and Firefly follow their own length, width and wheelbase, and the picture of the matching model is shown if there is none of the actual car.
- **ONVO and Firefly skins**: by default the skin matches the brand of the car you are viewing. You can also choose one yourself under Settings → Sync & settings → Appearance & photos, separately on each device. The web version, sign-in page, Mac main window, menu bar panel and desktop widget change together.
- **Mac sign-in window**: the layer of the security check no longer covers the form as soon as it opens.
- **Failed listening check-ins are made up**: if the NIO Radio listening check-in fails, it is tried again the same day and no longer waits until the next day because the app check-in is already done.
- **Switches on the check-in page are saved with one click**: you no longer have to scroll to the bottom and save the configuration. If saving fails, the switch goes back and the reason is shown. Turning on the switch for making up yesterday's check-in asks first, because it may use a make-up card right away.
- **Deleting, signing out and restoring backups in the Mac app**: deleting fixed costs, journeys and visitors, signing out of one of the accounts and restoring backups used to do nothing when clicked. They now ask first and then go ahead.

### v2.7.7

- **Fixed: 6 switches on the check-in page were not saved**: the NIO Radio listening check-in, collecting rewards of the task centre and communities, completing browsing tasks, opening mystery boxes on campaign pages, collecting mystery boxes from group chats and checking in to events all went back to off after you saved the check-in configuration. They are now saved correctly, as are the group box links and event ids. After the update, turn on the switches you need and save once more.

### v2.7.6

- **Battery rent no longer has to be entered**: for cars with a rented battery, NIO bills are read daily and counted in the cost review by billing period, including cars you have sold. Rent you already entered takes priority. If you have the saver pack and the bank charge differs from the bill, you can enter the amount yourself.
- **Battery health goes further back**: Energy → Battery & range uses every earlier trip to estimate how much energy the battery holds when full in each month and states the distance driven with this battery. For cars that have swapped batteries, only the current battery is considered.
- **Battery drain while parked**: the same page lists the average drain per day while parked for each of the last 12 months, without parking before and after charging and swaps.
- **Driving profile**: "Statistics" shows how far you typically drive in one trip, the longest trip, and the average distance per day and per year.

### v2.7.5

- **Tyre pressure and temperature are back**: NIO had been refusing the full vehicle status, and it can now be read again. The car drawing, the tyre card and the tyre pressure notifications all use it.
- **Earlier records are imported in one go on first use**: after you sign in, they are read continuously instead of in small batches every 10 minutes. There is a pause of 0.3 seconds after each trip, so several thousand trips take about an hour, and less with one car that is driven little. If NIO doesn't allow this speed, it slows down automatically, and no trips are missed. The home page shows the current step and about how long it will take. You can already look at what has been imported, and an interrupted import continues where it stopped.
- **Every earlier trip has its energy use and battery level at start and destination**, including short trips and those older than three months.
- **Estimates earlier charging**: calculated from the battery levels of the trips before and after, marked "Estimated", and counted in the number of charges and the energy. Several charges without driving in between count as one, and there is no exact time, place or cost.
- **More accurate charging energy**: calculated with the battery capacity read from NIO and updated automatically after a swap, no longer with the capacity you entered. Charging energy, energy use of trips and costs based on electricity prices change accordingly, back to when you started using the app.
- The average price of charging and swaps only uses records where both the cost and the energy are known, and no longer includes the cost of swaps without an energy value.
- **New trends page**: choose the last 7 days, the last 30 days, the last 12 months or everything, and all charts change together.
  - Distance: each of the last 12 months is next to the same month of the year before, with the difference to the same period last year.
  - Energy use: driving energy use by day, and overall energy use including parking by month.
  - Charging and swaps: the number of swaps and charges and their cost per day or month. This replaces the home charger chart, which needed an imported file.
  - Battery level and temperature: every reading for the last 7 days, and daily averages for longer periods.
- **Free swaps**: Energy → Swap archive shows how many swaps were free and how much they saved, and the timeline marks which ones. Each car is counted separately.
- **How many batteries a swap station has right now**: open a station you have visited in the "Swap archive" to see the available batteries for this car, the queue and the cars on their way. If no battery is available, it shows how long the fastest one still needs to charge.
- **Vehicle warnings**: warnings shown in the car appear on the home page and in the new "Vehicle warnings" card, and you are notified of new ones. You are also notified when the number of guard mode alerts goes up. Recordings still have to be watched in the NIO app.
- **Tyre pressure curves**: "Trends" shows how the pressure of the four tyres changes, recorded from this update on.
- **Fixed: overall energy use was too high**: on some days NIO's monthly report adds dozens of kWh too many, mostly around charging. It is now calculated from the battery level before and after each trip, as is the energy use of each battery in the swap archive, and the current month no longer has to wait until its end.
- **Fixed**: for swaps with an owner benefit, the full price is no longer counted as a cost. Total costs, statistics and the monthly report change accordingly, and earlier records are corrected the next time the orders are refreshed.

### v2.7.3

- **More readings in MQTT and Home Assistant**: each door and window, hood, tailgate, sunroof, charge port, modes such as guard and camping, charging voltage and current, time to full, charge limit, energy added, 12 V battery, update progress, start of the current state and more. The car can also be shown on the map of Home Assistant. Existing topics and fields are unchanged.
- **Charge limit corrected**: when the lock is not on, it no longer says that charging is limited to 90% and shows the actual limit of the car. When charging at a home charger, the charging type is no longer shown as a swap.
- **Adds earlier trips**: the time and distance of trips from before the installation are added from NIO in the background, with the energy use for those of 5 km or more in the last three months. Statistics, the driving calendar, the monthly report, achievements and journeys include them, and the trip list marks them "NIO". Start, destination and route are not stored, so these trips have no map and can't be categorized. Earlier charging can't be added, so the petrol money saved and the energy cost per km are still counted from the day you started using the app.
- **Overall energy use**: the statistics now show the energy use per 100 km including parking, as calculated by NIO.

### v2.7.2

- **Maintenance costs no longer have to be entered**: the amount paid and the amount covered by benefits are read automatically for each maintenance visit, including earlier ones, and counted in the cost review. You can change them, for example to add tyres you bought elsewhere.
- **Climb and descent of trips**: for trips of 5 km or more, the details show about how many metres you climbed and descended and the lowest and highest altitude. Bridges and tunnels are levelled between their two ends, and differences below 10 metres are not counted. Trips the app has already recorded are completed in the background. You can turn the automatic lookup off under "Map API".

### v2.7.1

- **Petrol money saved no longer has to be entered**: the petrol car for comparison is chosen by model, for example a BMW X7 for the ES9. Petrol prices are updated daily, and the price of 95 octane in the province of the trip on that day is used. To change the petrol car, the price or the province, open "Change petrol use and price" in the card.

### v2.7.0

- **Fixed**: a software update of the car is no longer recorded as a swap, and "Updating software" is shown during the update. Earlier wrong records are corrected automatically at startup, except those where you entered a cost or note.
- **Petrol money saved**: enter the petrol use and price of a comparable petrol car under Statistics → Totals to see how much you saved over the same distance. Each car is filled in separately.
- **The cost of each swap**: Energy → Swap archive lists the battery level before and after each swap, the energy gained and the price per kWh, and with an electricity price set, how much more it cost than charging. Earlier swaps are added in the background, back to December 2023.
- **Each battery**: how long it was used after being fitted, the distance driven, the energy use per 100 km, and the capacity estimated from the battery level.
- **Speed and energy use**: Statistics → Battery & range lists the energy use per 100 km at different speeds for the last 90 days.
- **Energy use before and after updates**: each version under "Software updates" shows the energy use per 100 km in the 30 days before and after the update and the change in driving energy at the same speed, without climate. It is not shown if there are too few trips.
- **Trip details**: now include the energy used and recovered as measured by NIO and the number of hard accelerations, hard brakings and sharp turns. Trips under 5 km don't have them.
- Earlier swap and energy data is read in batches in the background, so it takes several hours after the update to complete.

### v2.6.0

- **NIO Radio (Mac)**: listen to NIO Radio in the menu bar panel and on the desktop without signing in. It keeps playing after you close the panel. It is off by default. Turn it on under Settings → Sync & settings → Menu bar or in the right-click menu of the menu bar icon.
- **NIO Radio widget (Mac)**: separate from the car widget, with cover, progress and programmes. Click an entry to play it. Older songs that are mixed in at random are not listed. If you don't need the programmes, collapse them and keep only the player. Click the cover to open the full version.
- **Uses less power when idle (Mac)**: the app tells the window when there are new readings, so the window no longer asks every 0.3 seconds. A menu bar panel that was never opened no longer makes the system redraw all the time.
- **The background service uses less power**: in the Mac app and the Docker version, scheduled tasks only wake up when they are due and no longer read the settings file every second. Refreshing, checking in and saving settings still start right away.

### v2.5.2

- **Release notes are read automatically**: "Software updates" reads the official update announcements in the NIO app, arranges them by heading and item and adds a link to the original, so you no longer have to copy and paste. NIO publishes no announcement for some minor versions, and you can still add your own. What you write yourself is shown first, and clearing it brings back the official announcement. You have to be signed in to a NIO account.
- **The check-in status updates in time**: after you check in on a phone or another device, the Mac menu bar panel and the settings page change to "Checked in today" at the next rewards check and update the streak. They used to show the first result of the day all day long.

### v2.5.0

- **Monthly driving report**: after 9 am on the 1st of each month, last month's distance, number of charges and swaps, costs and fixed costs are sent automatically, compared with the month before, with several cars in one message. The Mac app shows a system notification, and once you enter a push address it is sent to your phone as well. You can turn it off under Settings → Sync & settings → Notifications.
- **Push to Telegram**: notifications, check-in results and the monthly report can all be sent to Telegram, and it can be used together with Feishu, WeCom and DingTalk.
- **Software updates**: version numbers are shown as names such as "Cedar 2.0.0", with NIO's release date, when the car changed to the version and how long it was used. The last version before recording started is added too. Release notes can be saved for each version: copy them from the phone app, and they are arranged into a list when pasted, or enter only the link of the article. Cars on the same version share them. NIO only provides the notes to the phone app, so they can't be fetched automatically.
- **Home page of the web version**: there is a new row below the vehicle status. Without changing the page you see where the car is parked and for how long, the last trip, the last charge or swap, this month's distance, number of charges and swaps and costs, and the battery level of every car and whether it needs charging. Click a heading to open the page. On phones, "My cars" comes first, and it is not shown if you only have one car.
- **Pages open faster**: opening pages such as statistics, orders, the trip map and the battery for the first time no longer takes a fixed extra 0.3 seconds. The web version is compressed during transfer, and page files and pictures that have not changed are not downloaded again, so it opens faster and uses less data on a phone away from home. Vehicle records are still read fresh every time and are not kept in the browser.
- **Smaller size**: the Mac app went from 36 MB to about 19 MB, and the installer and the Docker image are smaller too, with the same functions.
- **Polished interface**: web, phone and Mac windows now share the same fonts, sizes, spacing, buttons and tags, without two different sets of buttons. The system font is used, and digits have equal width and line up. On the Mac, the pages for trips, charging and swaps, geofences and others use the Mac blue and control sizes. The trip list shows place names, and coordinates only if neither end has a name. Battery levels have at most one decimal, and amounts that are not whole numbers have two.
- **Footer of the web version**: the current version number and a GitHub link are at the bottom of every page. Click the version number to see updates.
- **The push address has moved**: from Rewards → Points check-in to Settings → Sync & settings → Notifications. The address you entered before still works. You can send a test right there, and if it is not sent, the reason is shown.
- **Failed pushes are sent again**: if notifications, check-in results or the message about an expired sign-in can't be sent, they are tried again after 1 minute, 5 minutes, 15 minutes and 1 hour. A message sent later states its original time, and the reason for the failure is in Settings → Sync & settings → Log.
- **The background program of the Mac app recovers by itself**: if the program that does the recording quits unexpectedly, it is started again automatically, and you get a system notification if it fails to start several times. Recording used to stop without any message.
- **Display problems fixed**: when the computer or phone is in dark mode, the status tags of the web version no longer have light green text on light green. On the Mac, the title of the doors card no longer wraps after each character.
- **Fixed**: if the configuration file contains garbled characters or can't be read, saving one setting no longer clears the others. If the app is force quit while writing notifications, system notifications no longer stop for good.

### v2.4.1

- **New logo**: an M-shaped road logo designed for this project replaces the NIO logo on the web, browser tabs, the Mac app and the menu bar. Adding the page to the home screen of a phone now gives you an icon too.
- **Sign-in page illustration**: the photo of a NIO ES6 on the sign-in page is replaced by an illustration drawn for this project.
- **Menu bar**: the icon is redrawn for high-resolution screens. While there is no vehicle status yet, only the icon is shown, without the word "NIO".

### v2.4.0

- **Charging plan**: a new page under Overview that shows several cars together: which one to charge first tonight, how long each has been parked, how much battery it lost while parked and the level of the 12 V battery. You can set how many cars can charge at home at once, the battery level at which to charge and how many days of parking count as long. Without a home charger, it only tells you which car needs charging.
- **12 V battery history**: the reading of the 12 V battery is stored for good with each sample, and earlier readings are added automatically. Only some models return it.
- **Full cost overview**: enter battery rent, insurance and other fixed costs under Statistics → Totals. They are spread by day and included in the cost review and the charts by month and year. Once you enter the delivery date, the fixed costs per km are shown. If the rent changes, add a new period, and earlier costs stay the same.
- **Energy cost per km**: the energy cost per 100 km in the cost review is now shown per km, with the figure per 100 km below.
- **Swap archive**: a new page under Energy that sums up a car's number of swaps, stations visited, costs and usual interval, lists every swap by date, and finds series of swaps on long trips.
- **Swap map**: marks the swap stations you have visited on a map. The larger the dot, the more often you went there. Positions are looked up by station name in NIO's charging map without a key. Stations that can't be found can be marked on the map by hand. You can turn the lookup off under "Map API".
- **Fixed**: a swap station that is written in two ways in the orders is no longer counted as two.

### v2.3.0

- **Navigation of the web version**: functions, cars and account are in one row, with the pages of the current function in the row below. The click areas are larger, and the text lines up with the left edge of the page. Heading sizes, margins and backgrounds are the same on all pages. On wide screens the check-in calendar and the switches are side by side.
- **Smoother switching in the web version**: going back once returns to the previous page, and navigation and content no longer get out of step. There is no white flash when changing pages. A selected car is marked right away without waiting for the data.
- **12 V battery and fridge cards**: field names are now in Chinese, battery level and temperature have units, the fridge door shows open or closed, and the fridge mode shows its name.
- **Position privacy**: opening "Vehicle details" no longer sends the current position of the car to the place name service. Only geofence names and place names already on your machine are shown, and coordinates if there are none. It used to be sent even after you turned off the automatic lookup.

### v2.2.0

- **Route map**: "Trip map" draws all trips on one map and marks the places of charges and swaps that have a position. You can limit it to the last 30 days or this year.
- **Desktop widget (Mac)**: turn it on in the right-click menu of the menu bar icon or in the View menu. It stays on the desktop and is covered by other windows. It shows the current car by default. Right-click to fix it to one car or show all, and hold and drag to move it. The app draws it itself, so it is not in the widget gallery of the system, and it disappears when you quit NIO Mate.
- **Menu bar panel**: changed to a style close to macOS widgets. It shows one car by default and can be switched to "All" to see every car at once, and the next time it opens with the last choice. An unlocked car, open doors or windows, charging and a low battery are marked directly. If a car that is not shown needs attention, there is a dot next to its name. The reading schedule and sync log are no longer in the panel and can be found in the dashboard.
- **Temperature history**: Statistics → Trends shows the cabin and outside temperature, with every reading for the last 24 hours and 7 days and daily averages for longer periods, plus the lowest and highest value of each day.
- **Notification settings**: under Settings → Sync & settings → Notifications you can turn off each type on its own and set quiet hours. Nothing is sent during that time, and afterwards only if the situation still exists. You are always notified of an expired sign-in.
- **Pause a single car**: for a car you don't use for now, pause automatic reading under Settings → Sync & settings → Vehicle API. All existing records are kept.
- **Export GPX**: export one trip or several selected trips as GPX and open them in other map software. The file contains exact positions and times.
- **Share as image**: create an image of a single trip or a single charge. Place, route and cost are not shown by default.
- **Categorize several trips**: click "Select several" in the "Trip log" to set the category of several trips at once. Notes stay the same.
- **Choose geofences on the map**: when you create or edit a geofence, drag or tap the map to choose the position. A circle shows the area, and you don't have to enter coordinates.
- **Check-in calendar**: now shown by month, with the date and check-in status of each day, and you can go back to earlier months. Fixed: only the dates recorded by NIO Mate itself were counted, so there were too few. Missed days are marked as well.
- **New version notice**: checks GitHub for a new version once a day, notifies you and lists the changes and steps under Settings → App updates. In the Mac app you can also check for updates from the app menu.
- **Fixed**: after switching cars in the web version, the home page no longer briefly shows the readings of the previous car. If a drive was missed between two readings, the car no longer counts as parked all the time.

### v2.1.1

- **Last 7 days and last 30 days**: the statistics show distance, charging, swaps and costs of recent days by day. Parking fees are only counted by month and are not included.
- **Week review**: click a date in the driving calendar to see the distance, charging, swaps and costs of that week, compared with the week before.
- **Speed distribution and drain ranking**: the trip details list the share of time in each speed range, and "Places" can be sorted by battery drain per day.
- **Fixed**: the trip details no longer show an extra "null" if there are no highlights or no trips on the same route.
- **Fixed**: after opening the Mac app, the Dock icon no longer turns into a blue square. System notifications are sent in the name of NIO Mate and no longer shown as "Terminal".

### v2.1.0

The first version with installation packages: a DMG for the Mac and `ghcr.io/icekale/nio-mate` for Docker. The main changes since v2.0.0:

- **Service rewritten in Rust**: the desktop app and the Docker version share `nio-mated` and no longer need Node and Chromium at runtime. The Docker image is about 44 MB. The desktop shell changed from Electron to Tauri 2.
- **Settings**: units, theme, language and default range, which never had any effect, are removed. LFP batteries get matching charging advice. The battery capacity can now be set in the Mac app too.
- **Trip details**: routes are drawn on Amap and coloured by speed. The duration and energy use of trips on the same route can be compared. Two parts with a short stop in between can be joined and split again.
- **Charging information**: shows the expected time to full. Charging details have new curves of battery level, voltage and current, and you can choose another charge to compare the power at the same battery level.
- **MQTT**: the status and events of each car can be published to your own MQTT server, where Home Assistant recognizes them automatically.
- **Connect the Mac app to a server**: if the Docker version runs on a NAS, the Mac app can show its data and notifications directly and no longer reads from NIO itself.
- **Trip recording**: every car in the account is recorded without switching to it first. While driving, it is read once a minute. New are trip categories, rules, CSV export, and curves of speed and battery level.
- **Battery capacity**: enter the actual capacity under Settings → Vehicle & battery. If you changed to a battery of another capacity, energy use can be calculated by period.
- **Costs**: geofences support time-of-use prices and parking fees. New are the statistics page, the driving calendar, the year in review and the energy cost per 100 km, and several cars can be added together.
- **Navigation in groups**: the entries are now Overview, Trips, Energy, Statistics, Rewards and Settings, and the former pages are tabs inside them. Stock alerts moved to Rewards, and "Vehicle states" of the web version is now part of the timeline.
- **New pages**: Battery & range, Places, Journeys, and Achievements & posters.
- **Maps**: the base map now comes from Amap, and place names come from OpenStreetMap by default. Neither needs a key. You can also enter an Amap "Web service" key to look up place names with Amap. Place name data © OpenStreetMap contributors.
- **Notifications**: arriving at and leaving geofences, and every 10,000 km. The macOS version shows a system notification when the sign-in expires.
- **Notices on the home page**: the home page of the macOS version directly states an unlocked car, open doors or windows and a low battery, and a dot in the sidebar marks the entry with the problem. When the sign-in has expired, you can sign in again directly from the notice. The page updates automatically when the background sync is finished.
- **New car drawing**: drawn to the real proportions of the model. Open doors swing outwards, open windows show how far they are open, and the position is stated next to them.
- **Simpler vehicle details**: cards without data are collapsed automatically, the end of the page states which ones, and you can expand them at any time. The two stock cards are renamed "Swap voucher alerts" and "Driving service voucher alerts", also in notifications and the log. The small buttons on cards only appear when you point at them.
- **More accurate trips**: distance is calculated from the odometer, short drives of a few minutes are recorded too, and existing trips are recalculated automatically. While driving, the car really is read once a minute. Parking is no longer mistaken for charging. The doors, tailgate and hood on the home page of the web version are no longer shown as "Incomplete".
- **More complete charging records**: if there is no new reading for several hours while charging, the record is completed from the change in battery level and no longer split in two or missing the energy in between. Without a NIO API entered, "Distance today" and "Latest trip" use the trips recorded by the app. A parked car that is not charging is no longer shown as "Charging".
- **Maintenance records**: "Service orders" lists the time, store and items of each maintenance visit. NIO's orders contain no amounts. You can enter them yourself, and they are then counted in the cost review.
- **Comparisons and estimates**: unfinished months and years are also compared with the same part of the previous period. "Battery & range" estimates how much battery is left after driving to your regular places one way and there and back.
- **Backups include the database**: trips, charging, geofences, journeys and parking spot notes are exported and restored with the backup. Old backups still work.

### v2.0.0

- **macOS menu bar dashboard**: click the menu bar icon to open a panel in macOS style with the vehicle status, battery level, range, check-in, reward tasks, a countdown to the next automatic reading and the latest sync log. You can refresh, check in and check right away, and switch between cars. The native menu is still available with a right click.
- **Local session encryption**: the sign-in session is now stored encrypted with a random local key in the app data folder (AES-256-GCM). It no longer depends on the macOS Keychain, and repackaging or restarting no longer brings up the authorization window again and again.
- **Stable local signature**: the local ad hoc signature uses fixed designated requirements and a fixed identifier, so later builds can keep their system permissions.
- **Same functions as the Docker version**: making up missed check-ins and collecting rewards of reward tasks automatically, collecting rewards of the task centre and communities, automatic browsing, opening mystery boxes and those on campaign pages, mystery boxes from group chats, event check-in and the automatic NIO Radio check-in.

<details>
<summary>v1.x changelog</summary>

### v1.11.2

- When the live status service returns HTTP 200 with a business code for not signed in, the widget status of the selected car is queried next. The renewal process still runs when the response clearly says that the token has expired.

### v1.11.1

- If the list of cars is loaded but the live status alone refuses access, the widget status of the selected car is queried automatically. The available data depends on the rights of the account in the widget API.
- The HTTP status and business error code of the status API are kept, so that the whole account is not wrongly reported as expired.

### v1.11.0

- The desktop app has built-in sign-in through the official NIO website, session checks and renewal, selection between several cars and separate data folders.
- Added the daily points check-in, with confirmation of the result and retries after a failure.
- On first start you can go directly to the account settings. Local earlier data is left out of the build.


### v1.10.0

- **Adjusted interface**: added a third main interface that follows the light or dark appearance of the system and brings together key information, status by category and the sync entry
- **Local car photos**: you can choose pictures from your computer for five angles. Photos are only stored in the local data folder and never enter the installer or the repository
- **Drag to change the angle**: car photos can be changed by dragging left or right and with the arrow keys, and missing angles are skipped automatically
- **Reliability**: uploading a picture that is too large returns a clear error, and the cutout cache is limited to five items and cleans up failed ones automatically
- **README**: reorganized the download links, introduction and overview of functions

### v1.9.9

- **Car drawing**: placed in the centre with the front facing left, and the home charger moved to the right. Tooltips near the right edge open to the left and are no longer cut off

### v1.9.8

- **Car drawing**: the cabin tooltip moved to the top left inside the drawing and no longer covers the cards below

### v1.9.7

- **Interface**: you can switch between the old and the new interface in the data sync page. The new one follows the light or dark appearance of the system and has a car drawing at the top

### v1.9.6

- **Update token**: select the API that has expired, with the full address at the top and the bearer token below

### v1.9.5

- **Daily distance**: the title and total show one decimal and no longer a long row of decimals

### v1.9.4

- **Home charger chart**: the title is now duration / sessions / energy, and the total is kept
- **View by month**: click the month button to show a whole month, and use the left and right arrows to move between months with charging records

### v1.9.2

- **Home charger statistics**: a fourth chart in the trends, with the same date range and zoom as battery level and distance, showing the energy charged per day
- **Home charger card**: shows the status of the charger, schedule and last charge. The site certificate can be opened to view its JSON
- **Update token**: after pasting a bearer token or HAR, the vehicle status and swap orders are refreshed. The monthly home charger statistics in the HAR are written to `power.json`
- **Swap orders**: use the service order API by default and read up to the last page. The default interval is 1 day, with 12 hours and 6 hours as options

### v1.7.0

- **Error categories**: when reading the vehicle or swaps, an expired sign is distinguished from an invalid token, and the settings page and status badge give specific advice on how to fix it
- **Corrected coordinates**: GCJ-02 → WGS-84, so that routes on the map and place name lookups use the right coordinates
- **Capture check**: when a vehicle URL is saved, the completeness of `field=` is checked, with a warning if key fields are missing
- **Order ledger**: swap orders are stored in a ledger by `orderNo`. Earlier ones are filled in page by page with 50 per page, and after that the latest 10 are read and upserted

### v1.6.0

- **Reading intervals**: follow the data sync configuration exactly. While driving, the driving interval applies at any time of day, otherwise the day or night interval. Changes apply right away
- **Reliability**: a global lock for vehicle reads prevents concurrent writes to history, a guard prevents concurrent refreshes, history.json is validated, and a warning at the top marks fallback data
- **API status**: configuration detection matches the fetch scripts (widget / legacy URL / check-in token), and the check-in has its own sync time
- **Daily path**: switches to today automatically after midnight, with fixes for path simplification and marker keys
- **Other**: fixed a race in card layout hydration, avoided duplicate API reads at startup, and removed duplicate check-ins in `refresh("all")`

### v1.5.1

- **Data sync**: the titles of the vehicle, swap and check-in APIs show a ✓ / ✕ status (based on the latest reading)
- **Daily driving path**: fixed the base map not loading inside a collapsed panel, and added direction arrows and start → destination labels

### v1.5.0

- **Daily driving path fixed**: uses the real samples in `history.json` throughout, filters out invalid GPS positions, and aligns position timestamps with the marker of the current position
- Removed simulated earlier data. The page says "No data" when `history.json` on the server is empty
- The interval at which the front end reads the JSON adapts to the driving, day and night schedule. The timer only reads local JSON and no longer triggers the API as well
- The API is not read again within 5 minutes of returning to the window, and reverse geocoding results are cached
- Trend charts are downsampled (at most 180 points per chart), and card components are optimized with memo
- JSON is written atomically, and the Vite and NAS nginx proxies for `/api/fetch-log` and `/api/card-layout` were added
- Development: `npm run typecheck`. DevTools only open automatically with `NIO_DEVTOOLS=1`

### v1.4.0

- **Trends**: three charts for battery level (last 1 / 3 days), **daily distance** (last 7 / 15 days) and odometer (last 7 / 15 days)
- The daily distance sums up the increase of the odometer by calendar day, and a line shows the distance driven each day
- Charts support start and end dates, zooming and panning, and the Y axis of the battery level has fixed 10% steps
- Fixed the display of the charging power (the API uses W, and the interface converts it to kW)
- The limit for stored history records was raised to 2000

### v1.3.0

- **Log**: Data sync → Log shows the vehicle, swap and check-in readings
- Shows the **API request** (full URL / body), **reading details** and the **full API response** (collapsible)
- On failure, the reason and advice on how to fix it are shown. Swap order summaries use the correct fields (station, status name)
- The log is stored in `fetch-log.json` with at most 500 entries, and the list scrolls on its own inside the pop-up
- Background scrolling is locked while the log is open, so that the dashboard doesn't move along

### v1.2.0

- Trends: battery level, range and odometer can be switched between the last **1 / 3 / 5 / 7 days**, with statistics for the period
- Check-in: if still not checked in after 9 am, it is **retried every 5 minutes**. Refreshing the vehicle also updates the check-in status
- Vehicle data: `vehicle.json` is no longer overwritten when the API fails. The front end checks `data.status`, so that the dashboard no longer goes blank
- Fixed a false CLI warning about `import.meta` after Electron packaging (`cli-main.ts`)

### v1.1.0

- 26 vehicle status cards that can be dragged, hidden and viewed as RVS JSON
- Service order cards and a collapsible order table
- Check-in API: read daily at 9:00, and on the first start after 9 am if missed
- Three-column layout for card management, menu bar settings and API configuration, collapsed by default
- RVS responses are normalized automatically and work with the field layout of the new API
- Removed the unused `VehicleMap` and `AlertPanel` components

### v1.0.0

- First version: menu bar, vehicle dashboard, swap orders, Electron packaging

</details>

## Disclaimer

This project is for personal learning and the exchange of ideas and is not affiliated with NIO. Use the token of your own account, and do not upload `config.env` or any file containing tokens to a public repository.

## License

This project is released under the **GNU Affero General Public License v3.0 or later (AGPL-3.0-or-later)**. See [LICENSE](LICENSE) and [NOTICE](NOTICE) for details. The MIT-licensed parts based on [real3841/NIO-Dash](https://github.com/real3841/NIO-Dash) retain the original copyright and licence notices.

This project is developed independently and is not affiliated with NIO, Tesla, Inc. or the TeslaMate project.
