package main

import (
	"strings"
	"testing"
)

func TestOnlyBypassIsNotAsked(t *testing.T) {
	if s := unasked([]byte(`{"hook_event_name":"PermissionRequest","permission_mode":"bypassPermissions","tool_name":"Bash"}`)); !strings.Contains(s, `"behavior":"deny"`) || strings.Contains(s, "allow") {
		t.Fatal(s)
	}
	for _, in := range []string{`{"hook_event_name":"PermissionRequest","permission_mode":"auto"}`, `{"hook_event_name":"PreToolUse","permission_mode":"bypassPermissions"}`, `{}`, `x`} {
		if s := unasked([]byte(in)); s != "" {
			t.Fatal(in, s)
		}
	}
}
