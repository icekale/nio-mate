package main

import (
	"syscall"

	"golang.org/x/sys/unix"
)

// 发出去的数据 5 秒没有人确认就断开。系统默认要等十几分钟，走出家门时页面会一直转。
func giveUpSoon(_, _ string, c syscall.RawConn) error {
	return c.Control(func(fd uintptr) { unix.SetsockoptInt(int(fd), unix.IPPROTO_TCP, unix.TCP_USER_TIMEOUT, 5000) })
}
