package main

import (
	"context"
	"fmt"
	"io"
	"net"
	"net/http"
	"net/http/httptest"
	"net/url"
	"strings"
	"testing"
	"time"

	"tailscale.com/tsnet"
	"tailscale.com/tstest/integration"
	"tailscale.com/tstest/integration/testcontrol"
	"tailscale.com/types/logger"
)

func until(t *testing.T, what string, ok func() bool) {
	t.Helper()
	for end := time.Now().Add(20 * time.Second); time.Now().Before(end); time.Sleep(50 * time.Millisecond) {
		if ok() {
			return
		}
	}
	t.Fatal("等不到：" + what)
}

// 从头走一遍：在家直连，登录，出门后经 Tailscale 连到同一个地址，回家后又直连。用本机的假控制服务器。
func TestHomeAndAway(t *testing.T) {
	control = ""
	fake := &testcontrol.Server{DERPMap: integration.RunDERPAndSTUN(t, logger.Discard, "127.0.0.1"), Logf: logger.Discard}
	fake.HTTPTestServer = httptest.NewUnstartedServer(fake)
	fake.HTTPTestServer.Start()
	defer fake.HTTPTestServer.Close()
	control = fake.HTTPTestServer.URL

	// 服务器：每次回答是从哪条路来的
	page := func(way string) http.Handler {
		return http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
			if r.URL.Path == "/health" {
				io.WriteString(w, `{"ok":true}`)
				return
			}
			if r.URL.Path == "/slow" {
				time.Sleep(3 * time.Second)
			}
			body, _ := io.ReadAll(r.Body)
			fmt.Fprintf(w, "%s %s %s %s %s", way, r.Method, r.URL.RequestURI(), r.Header.Get("Cookie"), body)
		})
	}
	home, err := net.Listen("tcp", "127.0.0.1:0")
	if err != nil {
		t.Fatal(err)
	}
	address := home.Addr().String()
	_, port, _ := net.SplitHostPort(address)
	direct := &http.Server{Handler: page("直连")}
	go direct.Serve(home)
	nas := &tsnet.Server{Dir: t.TempDir(), Hostname: "nas", ControlURL: control, UserLogf: logger.Discard}
	defer nas.Close()
	if _, err := nas.Up(context.Background()); err != nil {
		t.Fatal(err)
	}
	inside, err := nas.Listen("tcp", ":"+port)
	if err != nil {
		t.Fatal(err)
	}
	go http.Serve(inside, page("Tailscale"))

	phone := newTailnet(t.TempDir()+"/phone", "phone")
	defer phone.logout()
	local, err := phone.listen()
	if err != nil {
		t.Fatal(err)
	}
	proxy, _ := url.Parse(fmt.Sprintf("http://127.0.0.1:%d", local))
	browser := http.Client{Transport: &http.Transport{Proxy: func(*http.Request) (*url.URL, error) { return proxy, nil }}}
	post := func(url string) string {
		request, _ := http.NewRequest("POST", url+"/api/x?a=1;b", strings.NewReader("内容"))
		request.Header.Set("Cookie", "dash_auth=1")
		response, err := browser.Do(request)
		if err != nil {
			return err.Error()
		}
		defer response.Body.Close()
		body, _ := io.ReadAll(response.Body)
		return string(body)
	}

	server := "http://" + address
	phone.allow(server, "", "")
	if got := post(server); got != "直连 POST /api/x?a=1;b dash_auth=1 内容" {
		t.Fatal("在家：", got)
	}
	if phone.server != nil {
		t.Error("在家不应该启动 Tailscale")
	}
	if got := post("http://example.com"); !strings.Contains(got, "只能访问") {
		t.Error("其他地址：", got)
	}

	// 登录，选服务器是哪台设备
	fake.RequireAuth = true
	if _, err := phone.start(); err != nil {
		t.Fatal(err)
	}
	until(t, "登录地址", func() bool { return phone.status().Login != "" })
	fake.CompleteAuth(phone.status().Login)
	until(t, "设备列表", func() bool { return len(phone.status().Devices) == 1 })
	phone.allow(server, phone.status().Devices[0].Address, "")
	if err := phone.check(server); err != nil {
		t.Fatal(err)
	}

	direct.Close()
	phone.networkChanged()
	if got := post(server); got != "Tailscale POST /api/x?a=1;b dash_auth=1 内容" {
		t.Fatal("在外面：", got)
	}
	// 服务器很久才回答：等它，不当成没有人用
	idleAfter = time.Second
	if response, err := browser.Get(server + "/slow"); err != nil || response.StatusCode != http.StatusOK {
		t.Error("很慢的请求：", response, err)
	}
	idleAfter = time.Minute
	// 换成直接填 Tailscale 地址：连填的这台，不连以前选的设备
	other := "http://" + net.JoinHostPort(phone.status().Devices[0].Address, port)
	phone.allow(other, "100.64.99.99", "")
	if got := post(other); !strings.HasPrefix(got, "Tailscale") {
		t.Error("填 Tailscale 地址：", got)
	}
	// 隔了很久才又打开：重新启动，不用再登录
	phone.used.Store(0)
	phone.transport.CloseIdleConnections()
	if got := post(server); !strings.HasPrefix(got, "Tailscale") {
		t.Error("隔了很久：", got)
	}

	// 提示要说清是哪一步不行：Tailscale 已连接，只是服务器没有回应
	phone.allow(server, "100.64.99.99", "")
	phone.transport.CloseIdleConnections()
	if err := phone.check(server); err == nil || !strings.Contains(err.Error(), "访问规则") {
		t.Error("服务器没有回应：", err)
	}
	phone.allow(server, phone.status().Devices[0].Address, "")

	if home, err = net.Listen("tcp", address); err != nil {
		t.Fatal(err)
	}
	direct = &http.Server{Handler: page("直连")}
	defer direct.Close()
	go direct.Serve(home)
	phone.networkChanged()
	until(t, "回家后直连", func() bool { return strings.HasPrefix(post(server), "直连") })

	phone.logout()
	direct.Close()
	phone.networkChanged()
	until(t, "关闭后的提示", func() bool { return strings.Contains(post(server), errOff.Error()) })
	phone.allow(server, "", "")
	until(t, "重新打开后的提示", func() bool { return strings.Contains(post(server), errLogin.Error()) })
}

// 填了外网地址：在家直连，出门走外网地址，都不启动 Tailscale。服务器要看到外网的地址，否则会拒绝。
func TestPublicAddress(t *testing.T) {
	page := func(way string) http.HandlerFunc {
		return func(w http.ResponseWriter, r *http.Request) {
			if r.URL.Path == "/slow" {
				time.Sleep(500 * time.Millisecond)
			}
			if r.URL.Path == "/down" {
				w.WriteHeader(530)
				return
			}
			if r.URL.Path == "/failed" {
				w.Header().Set("Content-Type", "application/json; charset=utf-8")
				w.WriteHeader(http.StatusBadGateway)
				io.WriteString(w, `{"error":"蔚来没有回应"}`)
				return
			}
			body, _ := io.ReadAll(r.Body)
			if r.URL.Path == "/health" {
				body = []byte(`{"ok":true}`)
			} else {
				fmt.Fprintf(w, "%s %s %s %s ", way, r.Host, r.Header.Get("Origin"), r.Header.Get("Cookie"))
			}
			w.Write(body)
		}
	}
	home := httptest.NewServer(page("直连"))
	outside := httptest.NewUnstartedServer(page("外网"))
	outside.EnableHTTP2 = true
	outside.StartTLS()
	defer outside.Close()

	phone := newTailnet(t.TempDir(), "phone")
	phone.public.TLSClientConfig = outside.Client().Transport.(*http.Transport).TLSClientConfig.Clone()
	local, err := phone.listen()
	if err != nil {
		t.Fatal(err)
	}
	proxy, _ := url.Parse(fmt.Sprintf("http://127.0.0.1:%d", local))
	browser := http.Client{Transport: &http.Transport{Proxy: func(*http.Request) (*url.URL, error) { return proxy, nil }}}
	post := func(path string) string {
		request, _ := http.NewRequest("POST", home.URL+path, strings.NewReader("内容"))
		request.Header.Set("Origin", home.URL)
		request.Header.Set("Cookie", "dash_auth=1")
		response, err := browser.Do(request)
		if err != nil {
			return err.Error()
		}
		defer response.Body.Close()
		body, _ := io.ReadAll(response.Body)
		return string(body)
	}

	phone.allow(home.URL, "", outside.URL)
	if got, want := post("/api"), "直连 "+strings.TrimPrefix(home.URL, "http://")+" "+home.URL+" dash_auth=1 内容"; got != want {
		t.Fatal("在家：", got)
	}
	// 断开以后不等系统通知，正在发的内容也不能丢
	home.Close()
	if got, want := post("/api"), "外网 "+strings.TrimPrefix(outside.URL, "https://")+" "+outside.URL+" dash_auth=1 内容"; got != want {
		t.Fatal("在外面：", got)
	}
	// 刷新页面会取消还没有回答的请求，不能因此又去试直连
	reload, cancel := context.WithTimeout(context.Background(), 100*time.Millisecond)
	defer cancel()
	request, _ := http.NewRequestWithContext(reload, "GET", home.URL+"/slow", nil)
	browser.Do(request)
	time.Sleep(100 * time.Millisecond)
	to := phone.routes[strings.TrimPrefix(home.URL, "http://")]
	to.mu.Lock()
	if !to.known || to.near {
		t.Error("取消请求以后又去试直连")
	}
	to.mu.Unlock()
	if got := post("/failed"); !strings.Contains(got, "蔚来没有回应") {
		t.Error("服务器自己的错误：", got)
	}
	if got := post("/down"); !strings.Contains(got, "cloudflared") || !strings.Contains(phone.status().Problem, "cloudflared") {
		t.Error("隧道没有连上：", got)
	}
	if post("/api"); phone.status().Problem != "" {
		t.Error("恢复以后还有原来的提示")
	}
	if phone.server != nil {
		t.Error("不应该启动 Tailscale")
	}
}

// 提示跟随手机的语言
func TestLanguage(t *testing.T) {
	defer func() { english = false }()
	phone := newTailnet(t.TempDir(), "phone")
	// 没有人在听的地址：直连和外网地址都连不上
	away := "http://127.0.0.1:1"
	for _, want := range []struct {
		english         bool
		missing, public string
	}{
		{false, "还没有连接服务器", "连不上外网地址 " + away + "，请检查手机的网络"},
		{true, "No server is connected yet", "Can't reach the public address " + away + ". Check the phone's network"},
	} {
		english = want.english
		if err := phone.check("http://nas:17861"); err == nil || err.Error() != want.missing {
			t.Error("没有服务器：", err)
		}
		phone.allow(away, "", away)
		request, _ := http.NewRequest("GET", away+"/api", nil)
		phone.send(request)
		if got := phone.status().Problem; got != want.public {
			t.Error("连不上外网地址：", got)
		}
	}
}
