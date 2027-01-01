import { t } from "../../apps/web/i18n.js";
import { useEffect, useState } from "react";
import { connectedServer, homeKey } from "../lib/reader";
import { fmtTime } from "../lib/vehicle";
import { Copied, useKey } from "./ReaderPanel";

function Direct({ server }: { server?: string }) {
  const { reader, error, busy, change, places } = useKey(homeKey);
  return <>
    <p className="muted api-hint">{t`让 Home Assistant 读这里的车况。只能读，不能改记录，也不能控制车。在 Home Assistant 里安装「NIO Mate」插件，添加集成时填下面生成的地址和密钥。`}</p>
    {error && <p className="problem" role="alert">{error}</p>}
    {!reader && !error && <p className="muted">{t`加载中…`}</p>}
    {reader && !reader.on && <div className="row">
      <button type="button" className="btn primary" disabled={busy} onClick={() => void change(homeKey.make)}>{t`生成密钥并开启`}</button></div>}
    {reader?.on && <>
      {reader.key ? <section className="reader-new">
        <p className="reader-once" role="status">{t`密钥已生成，只显示这一次，请现在就填到 Home Assistant 里。`}</p>
        <div className="home-key"><span>{t`地址`}</span><Copied text={server ?? reader.address ?? ""} /></div>
        <div className="home-key"><span>{t`密钥`}</span><Copied text={reader.key} /></div>
        <p className="muted api-hint">{t`Home Assistant 所在的设备要能打开这个地址。在同一个局域网时，填局域网地址。`}</p>
      </section>
        : <p role="status">{reader.usedAt ? t`已开启，最近一次使用是 ${fmtTime(reader.usedAt)}` : t`已开启，还没有用过`}</p>}
      <label className="row checkin-switch">
        <input type="checkbox" role="switch" checked={reader.places} disabled={busy} onChange={event => void places(event.target.checked)} />
        <span>{t`也给车辆位置`}<small className="env-field-hint">{t`关掉后，Home Assistant 的地图上没有车，其他照常。`}</small></span>
      </label>
      <div className="row">
        <button type="button" className="btn" disabled={busy}
          onClick={() => void change(homeKey.make, t`换了以后，原来的密钥马上不能用，要在 Home Assistant 里改成新的。`, t`换一个`)}>{t`换一个密钥`}</button>
        <button type="button" className="btn" disabled={busy}
          onClick={() => void change(homeKey.turnOff, t`关闭后，Home Assistant 马上读不到车况。以后再开启会生成新的密钥。`, t`关闭`)}>{t`关闭‖接入 Home Assistant`}</button>
      </div>
    </>}
  </>;
}

/** 直接接入只能连 Docker 版：Mac 应用不回答别的设备，连接着服务器时才有地址可填 */
export function HomeAssistantPanel({ onMqtt }: { onMqtt: () => void }) {
  const mac = Boolean(window.nioAccount);
  const [server, setServer] = useState<string | null>();
  useEffect(() => { if (mac) connectedServer().then(setServer, () => setServer(null)); }, [mac]);
  const direct = !mac || Boolean(server);
  return <div className="sync-hub-panel-body reader">
    <div className="runtime-log-embedded-head"><h3 className="runtime-log-embedded-title">Home Assistant</h3></div>
    {direct ? <Direct server={server ?? undefined} />
      : server === null && <p className="muted api-hint">{t`Mac 版只回答这台 Mac 上的软件，Home Assistant 连不上，请用 MQTT 接入。用 Docker 版时可以直接接入，不需要 MQTT 服务器。`}</p>}
    <div className="home-mqtt">
      <p className="muted api-hint">{direct
        ? t`也可以用 MQTT 接入：车况发布到你自己的 MQTT 服务器，Home Assistant 连接同一台服务器后自动出现车辆。两种只开一种，否则每辆车会出现两次。`
        : t`在 MQTT 设置里填写你自己的 MQTT 服务器，Home Assistant 连接同一台服务器后自动出现车辆。`}</p>
      <button type="button" className="btn" onClick={onMqtt}>{t`打开 MQTT 设置`}</button>
    </div>
  </div>;
}
