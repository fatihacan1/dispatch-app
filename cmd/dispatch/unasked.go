package main

import "encoding/json"

const unaskedWords = "Not run, and the user was not asked: they chose to work without questions. Claude Code stops a removal when it cannot tell what would be removed. " +
	"If it is something you made or were told to remove, name its whole literal path in the rm command, without a cd before it, a variable or $(...); that goes through the same check. " +
	"Otherwise leave it, go on with the rest of the task, and say at the end what was left."

// unasked answers a permission question in bypass mode with no. It never says yes: what Claude Code holds back there is a removal that could
// take far more than was meant. In every other mode it is silent, and the question is asked as always.
func unasked(data []byte) string {
	var in struct {
		Event string `json:"hook_event_name"`
		Mode  string `json:"permission_mode"`
	}
	if json.Unmarshal(data, &in) != nil || in.Event != "PermissionRequest" || in.Mode != "bypassPermissions" {
		return ""
	}
	out, _ := json.Marshal(map[string]any{"hookSpecificOutput": map[string]any{"hookEventName": in.Event, "decision": map[string]any{"behavior": "deny", "message": unaskedWords}}})
	return string(out)
}
