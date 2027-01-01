// 应用内的 Tailscale。它不占用系统 VPN，只在本机开一个代理，并且只转发到用户自己的服务器：
// 能直接连上时直连，连不上才经 Tailscale 或外网地址。设计见 docs/adr/0029 和 0030。
package main

import (
	"context"
	"crypto/tls"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net"
	"net/http"
	"net/http/httputil"
	"net/netip"
	"net/url"
	"os"
	"strings"
	"sync"
	"sync/atomic"
	"time"

	"tailscale.com/ipn/ipnstate"
	"tailscale.com/net/tsaddr"
	"tailscale.com/tsnet"
)

const (
	// 直连的服务器多久没有回应，就算不在同一个网络
	directWait = 2 * time.Second
	// 直连这么久还没有结果，就同时启动 Tailscale 或连外网地址，在外面少等一会儿；在家用不着
	headStart = 400 * time.Millisecond
	readyWait = 20 * time.Second
	// Tailscale 连上以后，服务器多久没有回应就算连不上
	insideWait = 8 * time.Second
)

// 没有人用时关掉，免得在后台一直费电
var idleAfter = time.Minute

// 手机不是中文时为真，由 Tailnet.kt 在 open 时告诉
var english bool

// 显示在应用里的一句话
type words struct{ zh, en string }

func (w words) Error() string {
	if english {
		return w.en
	}
	return w.zh
}

var (
	errLogin    = words{"需要重新登录 Tailscale", "Please sign in to Tailscale again"}
	errApproval = words{"等待管理员在 Tailscale 后台批准这台设备", "Waiting for an administrator to approve this device in the Tailscale admin console"}
	errOffline  = words{"连不上 Tailscale，请检查网络", "Can't reach Tailscale. Check the network"}
	errOff      = words{"外网访问已关闭", "Remote access is off"}
	errGone     = errors.New("不能直连了")
)

// 只在测试时由编译参数指定
var control string

type route struct {
	url    string // 应用里填的服务器地址
	inside string // 在 Tailscale 里的地址和端口
	only   bool   // 地址本身就是 Tailscale 的，不试直连：运营商的内网也用这一段地址
	public string // 外网的 https 地址，例如 Cloudflare Tunnel。填了就不经 Tailscale

	mu    sync.Mutex
	known bool
	near  bool
}

func (r *route) forget() {
	r.mu.Lock()
	r.known = false
	r.mu.Unlock()
}

type tailnet struct {
	dir, name string
	transport *http.Transport
	public    *http.Transport // 连外网地址，照常核对证书
	proxy     *httputil.ReverseProxy
	used      atomic.Int64
	busy      atomic.Int64 // 正在等服务器回答的请求

	// 启动、关闭和退出登录一个一个来，可能要几秒
	life sync.Mutex
	// 界面线程会等 mu，拿着它时不做慢的事
	mu      sync.Mutex
	server  *tsnet.Server
	routes  map[string]*route
	problem string
	off     bool
}

func newTailnet(dir, name string) *tailnet {
	t := &tailnet{dir: dir, name: name, routes: map[string]*route{}}
	t.transport = &http.Transport{DialContext: t.dial, DisableCompression: true, IdleConnTimeout: 30 * time.Second, MaxIdleConnsPerHost: 8}
	t.public = &http.Transport{
		DialContext: (&net.Dialer{Timeout: insideWait}).DialContext, TLSHandshakeTimeout: insideWait, IdleConnTimeout: 30 * time.Second,
		ForceAttemptHTTP2: true, DisableCompression: true,
		// 换了网络后，原来的连接可能一直没有动静
		HTTP2: &http.HTTP2Config{SendPingTimeout: 10 * time.Second, PingTimeout: 5 * time.Second},
	}
	t.proxy = &httputil.ReverseProxy{
		Transport:     roundTripper(t.send),
		FlushInterval: -1,
		Rewrite:       func(r *httputil.ProxyRequest) { r.Out.URL.RawQuery = r.In.URL.RawQuery },
		ErrorHandler: func(w http.ResponseWriter, _ *http.Request, err error) {
			t.mu.Lock()
			if t.problem == "" {
				t.problem = words{"服务器没有应答，NIO Mate 可能没有在运行", "The server did not answer. NIO Mate may not be running"}.Error()
			}
			t.mu.Unlock()
			http.Error(w, err.Error(), http.StatusBadGateway)
		},
	}
	return t
}

type roundTripper func(*http.Request) (*http.Response, error)

func (f roundTripper) RoundTrip(r *http.Request) (*http.Response, error) { return f(r) }

func (t *tailnet) send(r *http.Request) (*http.Response, error) {
	t.mu.Lock()
	to := t.routes[withPort(r.URL)]
	t.mu.Unlock()
	if to == nil || to.public == "" {
		return t.transport.RoundTrip(r)
	}
	if t.near(r.Context(), to) {
		direct := *r
		if r.Body != nil {
			direct.Body = io.NopCloser(r.Body) // 没有发出去时还要用
		}
		response, err := t.transport.RoundTrip(&direct)
		if !errors.Is(err, errGone) {
			return response, err
		}
	}
	response, err := t.sendPublic(r, to)
	if r.Context().Err() != nil {
		return response, err // 网页自己取消的，不是连不上
	}
	t.report(err)
	if err != nil {
		to.forget()
	}
	return response, err
}

// 网页以为自己一直在局域网地址上，服务器要看到的是外网地址，否则会当成别的网站发来的请求。
func (t *tailnet) sendPublic(r *http.Request, to *route) (*http.Response, error) {
	u, err := url.Parse(to.public)
	if err != nil {
		return nil, err
	}
	r = r.Clone(r.Context())
	r.URL.Scheme, r.URL.Host, r.Host = u.Scheme, u.Host, u.Host
	r.Header.Del("Referer")
	if r.Header.Get("Origin") == to.url {
		r.Header.Set("Origin", to.public)
	}
	response, err := t.public.RoundTrip(r)
	if err != nil {
		return nil, fmt.Errorf(words{"连不上外网地址 %s，请检查手机的网络", "Can't reach the public address %s. Check the phone's network"}.Error(), to.public)
	}
	// NIO Mate 自己也会回答 502，内容是 JSON，照原样交给网页
	if strings.HasPrefix(response.Header.Get("Content-Type"), "application/json") {
		return response, nil
	}
	switch response.StatusCode {
	case http.StatusBadGateway:
		err = words{"外网地址能打开，但它连不上 NIO Mate。请确认 NIO Mate 在运行，并检查 Cloudflare 里填的服务地址",
			"The public address opens, but it can't reach NIO Mate. Check that NIO Mate is running and the service URL entered in Cloudflare"}
	case 530: // Cloudflare 自己的状态码
		err = words{"Cloudflare 隧道没有连上，请确认服务器上的 cloudflared 在运行",
			"The Cloudflare tunnel is not connected. Check that cloudflared is running on the server"}
	}
	if err != nil {
		response.Body.Close()
		return nil, err
	}
	return response, nil
}

func withPort(u *url.URL) string {
	if port := u.Port(); port != "" {
		return net.JoinHostPort(u.Hostname(), port)
	}
	if u.Scheme == "https" {
		return net.JoinHostPort(u.Hostname(), "443")
	}
	return net.JoinHostPort(u.Hostname(), "80")
}

// 打开外网访问。还没有连接服务器时 server 是空的。
// device 是服务器在 Tailscale 里的地址；空的表示就用 server 里的地址（直接填了 Tailscale 地址，或有子网路由）。
// public 是外网的 https 地址，没有就是空的。
func (t *tailnet) allow(server, device, public string) {
	t.mu.Lock()
	defer t.mu.Unlock()
	t.off = false
	u, err := url.Parse(server)
	if err != nil || server == "" {
		return
	}
	addr := withPort(u)
	r := &route{url: server, inside: addr, public: public}
	if ip, err := netip.ParseAddr(u.Hostname()); err == nil {
		r.only = tsaddr.IsTailscaleIP(ip)
	}
	if device != "" && !r.only {
		_, port, _ := net.SplitHostPort(addr)
		r.inside = net.JoinHostPort(device, port)
	}
	if old := t.routes[addr]; old == nil || old.url != r.url || old.inside != r.inside || old.public != r.public {
		t.routes[addr] = r
		// 不再用连到原来那台设备的连接
		t.transport.CloseIdleConnections()
	}
}

func (t *tailnet) touch() { t.used.Store(time.Now().UnixMilli()) }

func (t *tailnet) stale() bool {
	return t.busy.Load() == 0 && time.Now().UnixMilli()-t.used.Load() > idleAfter.Milliseconds()
}

func (t *tailnet) current() (s *tsnet.Server, off bool) {
	t.mu.Lock()
	defer t.mu.Unlock()
	return t.server, t.off
}

func (t *tailnet) set(s *tsnet.Server) {
	t.mu.Lock()
	t.server = s
	t.mu.Unlock()
}

func (t *tailnet) start() (*tsnet.Server, error) {
	t.life.Lock()
	defer t.life.Unlock()
	running, off := t.current()
	if off {
		return nil, errOff
	}
	// 系统冻结过应用的话，原来的连接都断了，重新启动比等它恢复快
	if running != nil && t.stale() {
		t.set(nil)
		running.Close()
		running = nil
	}
	t.touch()
	if running != nil {
		return running, nil
	}
	if err := os.MkdirAll(t.dir, 0o700); err != nil {
		return nil, err
	}
	s := &tsnet.Server{Dir: t.dir, Hostname: t.name, ControlURL: control, UserLogf: func(string, ...any) {}}
	if err := s.Start(); err != nil {
		// 完全没有网络时会走到这里，下次再试
		s.Close()
		return nil, errOffline
	}
	t.set(s)
	go t.closeWhenIdle(s)
	return s, nil
}

func (t *tailnet) closeWhenIdle(s *tsnet.Server) {
	for done := false; !done; {
		time.Sleep(idleAfter / 4)
		t.life.Lock()
		running, _ := t.current()
		done = running != s
		if !done && t.stale() {
			t.set(nil)
			s.Close()
			done = true
		}
		t.life.Unlock()
	}
}

func statusOf(ctx context.Context, s *tsnet.Server) (*ipnstate.Status, error) {
	client, err := s.LocalClient()
	if err != nil {
		return nil, err
	}
	return client.Status(ctx)
}

// 启动并等到能用为止。需要登录或批准时马上返回，不干等。
func (t *tailnet) ready(ctx context.Context) (*tsnet.Server, error) {
	s, err := t.start()
	if err != nil {
		return nil, err
	}
	for {
		st, err := statusOf(ctx, s)
		switch {
		case err != nil:
			return nil, errOffline
		case st.BackendState == "Running":
			return s, nil
		case st.BackendState == "NeedsMachineAuth":
			return nil, errApproval
		case st.AuthURL != "":
			return nil, errLogin
		}
		select {
		case <-ctx.Done():
			return nil, errOffline
		case <-time.After(100 * time.Millisecond):
		}
	}
}

// 向 /health 确认对方就是服务器。连得上还不够：酒店、商场的登录页会应答任何地址。
// 这里不带凭据，也不核对证书；真正的请求由网页组件核对。
func healthy(ctx context.Context, server string, dial func(context.Context, string, string) (net.Conn, error)) bool {
	client := http.Client{
		Transport:     &http.Transport{DialContext: dial, DisableKeepAlives: true, TLSClientConfig: &tls.Config{InsecureSkipVerify: true}},
		CheckRedirect: func(*http.Request, []*http.Request) error { return http.ErrUseLastResponse },
	}
	request, err := http.NewRequestWithContext(ctx, http.MethodGet, server+"/health", nil)
	if err != nil {
		return false
	}
	response, err := client.Do(request)
	if err != nil {
		return false
	}
	defer response.Body.Close()
	var body struct{ OK bool }
	return response.StatusCode == http.StatusOK && json.NewDecoder(io.LimitReader(response.Body, 1024)).Decode(&body) == nil && body.OK
}

// 能不能直连。结果一直用到网络变化或连接失败；同时来的请求一起等这一次。
func (t *tailnet) near(ctx context.Context, r *route) bool {
	if r.only {
		return false
	}
	r.mu.Lock()
	defer r.mu.Unlock()
	if !r.known {
		early := time.AfterFunc(headStart, func() {
			ctx, cancel := context.WithTimeout(context.Background(), readyWait)
			defer cancel()
			if r.public == "" {
				t.ready(ctx)
			} else if request, err := http.NewRequestWithContext(ctx, http.MethodHead, r.public+"/health", nil); err == nil {
				// 先连好，不带凭据
				if response, err := t.public.RoundTrip(request); err == nil {
					response.Body.Close()
				}
			}
		})
		defer early.Stop()
		probe, cancel := context.WithTimeout(ctx, directWait)
		defer cancel()
		r.near = healthy(probe, r.url, new(net.Dialer).DialContext)
		r.known = ctx.Err() == nil
	}
	return r.near
}

func (t *tailnet) dial(ctx context.Context, _, addr string) (net.Conn, error) {
	t.mu.Lock()
	r := t.routes[addr]
	t.mu.Unlock()
	if r == nil {
		return nil, words{"不是这台服务器", "This is not the server"}
	}
	if t.near(ctx, r) {
		direct := net.Dialer{Timeout: directWait, Control: giveUpSoon}
		if c, err := direct.DialContext(ctx, "tcp", addr); err == nil {
			t.report(nil)
			return &directConn{c, t, r}, nil
		}
		r.forget()
	}
	if r.public != "" {
		return nil, errGone
	}
	c, err := t.dialInside(ctx, r)
	if err != nil {
		r.forget()
	}
	t.report(err)
	return c, err
}

func (t *tailnet) dialInside(ctx context.Context, r *route) (net.Conn, error) {
	starting, cancel := context.WithTimeout(ctx, readyWait)
	defer cancel()
	s, err := t.ready(starting)
	if err != nil {
		return nil, err
	}
	ctx, cancel = context.WithTimeout(ctx, insideWait)
	defer cancel()
	c, err := s.Dial(ctx, "tcp", r.inside)
	if err != nil {
		host, port, _ := net.SplitHostPort(r.inside)
		return nil, fmt.Errorf(words{"Tailscale 已连接，但 %s 没有回应。请确认服务器在线，并在 Tailscale 的访问规则里允许 %s 访问它的 %s 端口",
			"Tailscale is connected, but %s did not answer. Check that the server is online and that the Tailscale access rules allow %s to reach its port %s"}.Error(), host, t.name, port)
	}
	return &conn{c, t}, nil
}

func (t *tailnet) report(err error) {
	t.mu.Lock()
	defer t.mu.Unlock()
	t.problem = ""
	if err != nil {
		t.problem = err.Error()
	}
}

// 直连断了就重新判断走哪条路，不等系统通知换了网络
type directConn struct {
	net.Conn
	t *tailnet
	r *route
}

func (c *directConn) Read(b []byte) (int, error) {
	n, err := c.Conn.Read(b)
	if err != nil && err != io.EOF && !errors.Is(err, net.ErrClosed) {
		c.r.forget()
		// 其他空闲的连接也断了，不要一个一个去试
		c.t.transport.CloseIdleConnections()
	}
	return n, err
}

// 有数据来往就不算闲着
type conn struct {
	net.Conn
	t *tailnet
}

func (c *conn) Read(b []byte) (int, error)  { c.t.touch(); return c.Conn.Read(b) }
func (c *conn) Write(b []byte) (int, error) { c.t.touch(); return c.Conn.Write(b) }

// 本机代理。手机上的其他应用也能连到它，所以只转发到服务器，别的地址一律拒绝。
func (t *tailnet) ServeHTTP(w http.ResponseWriter, r *http.Request) {
	addr := r.Host
	if r.Method != http.MethodConnect {
		addr = withPort(r.URL)
	}
	t.mu.Lock()
	known := t.routes[addr] != nil
	t.mu.Unlock()
	if !known {
		http.Error(w, words{"只能访问 NIO Mate 服务器", "Only the NIO Mate server can be reached here"}.Error(), http.StatusForbidden)
		return
	}
	if r.Method != http.MethodConnect {
		// 恢复备份等请求可能超过一分钟才有回答，这时不算闲着
		t.busy.Add(1)
		defer func() { t.touch(); t.busy.Add(-1) }()
		t.proxy.ServeHTTP(w, r)
		return
	}
	remote, err := t.dial(r.Context(), "tcp", addr)
	if err != nil {
		http.Error(w, err.Error(), http.StatusBadGateway)
		return
	}
	defer remote.Close()
	local, buffered, err := http.NewResponseController(w).Hijack()
	if err != nil {
		return
	}
	defer local.Close()
	io.WriteString(local, "HTTP/1.1 200 OK\r\n\r\n")
	done := make(chan struct{}, 2)
	go func() { io.Copy(remote, buffered); done <- struct{}{} }()
	go func() { io.Copy(local, remote); done <- struct{}{} }()
	<-done
}

func (t *tailnet) listen() (int, error) {
	l, err := net.Listen("tcp", "127.0.0.1:0")
	if err != nil {
		return 0, err
	}
	go http.Serve(l, t)
	return l.Addr().(*net.TCPAddr).Port, nil
}

// 手机换了网络：重新判断能不能直连
func (t *tailnet) networkChanged() {
	t.mu.Lock()
	defer t.mu.Unlock()
	for _, r := range t.routes {
		// 正在判断的那一次可能还拿着锁
		go r.forget()
	}
	t.transport.CloseIdleConnections()
	t.public.CloseIdleConnections()
	if t.server != nil {
		if monitor, ok := t.server.Sys().NetMon.GetOK(); ok {
			monitor.InjectEvent()
		}
	}
}

type device struct {
	Name    string `json:"name"`
	Address string `json:"address"`
	Online  bool   `json:"online"`
}

type status struct {
	State   string   `json:"state"`
	Login   string   `json:"login"`
	Problem string   `json:"problem"`
	Devices []device `json:"devices"`
}

// 设置页每秒读一次，所以也算在用；不会自己启动 Tailscale。
func (t *tailnet) status() status {
	t.mu.Lock()
	s, out := t.server, status{Problem: t.problem, Devices: []device{}}
	t.mu.Unlock()
	if s == nil {
		return out
	}
	t.touch()
	ctx, cancel := context.WithTimeout(context.Background(), 5*time.Second)
	defer cancel()
	st, err := statusOf(ctx, s)
	if err != nil {
		return out
	}
	out.State, out.Login = st.BackendState, st.AuthURL
	for _, peer := range st.Peer {
		if len(peer.TailscaleIPs) > 0 {
			out.Devices = append(out.Devices, device{peer.HostName, peer.TailscaleIPs[0].String(), peer.Online})
		}
	}
	return out
}

// 不管能不能直连，都经 Tailscale 试一次，在家里就能知道出门后行不行。
func (t *tailnet) check(server string) error {
	u, err := url.Parse(server)
	if err != nil {
		return err
	}
	t.mu.Lock()
	r := t.routes[withPort(u)]
	t.mu.Unlock()
	if r == nil {
		return words{"还没有连接服务器", "No server is connected yet"}
	}
	c, err := t.dialInside(context.Background(), r)
	if err != nil {
		return err
	}
	defer c.Close()
	ctx, cancel := context.WithTimeout(context.Background(), insideWait)
	defer cancel()
	if !healthy(ctx, server, func(context.Context, string, string) (net.Conn, error) { return c, nil }) {
		return words{"这台设备上没有找到 NIO Mate，请选择运行 Docker 版的那台", "NIO Mate was not found on this device. Choose the one that runs the Docker version"}
	}
	return nil
}

// 关闭外网访问并删除登录信息；再调用 allow 才能启动。
func (t *tailnet) logout() {
	t.mu.Lock()
	t.off, t.problem = true, ""
	t.mu.Unlock()
	t.life.Lock()
	defer t.life.Unlock()
	if s, _ := t.current(); s != nil {
		ctx, cancel := context.WithTimeout(context.Background(), 5*time.Second)
		defer cancel()
		if client, err := s.LocalClient(); err == nil {
			client.Logout(ctx)
		}
		t.set(nil)
		s.Close()
	}
	t.transport.CloseIdleConnections()
	os.RemoveAll(t.dir)
}

func main() {}
