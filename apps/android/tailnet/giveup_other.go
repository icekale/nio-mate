//go:build !android

package main

import "syscall"

func giveUpSoon(string, string, syscall.RawConn) error { return nil }
