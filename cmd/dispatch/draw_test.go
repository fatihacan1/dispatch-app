package main

import (
	"encoding/xml"
	"html"
	"io"
	"regexp"
	"strconv"
	"strings"
	"testing"
)

// drawn draws, and checks what holds for every picture: it is sound XML and nothing lies outside it.
func drawn(t *testing.T, args ...string) string {
	t.Helper()
	_, s, err := draw(args)
	if err != nil {
		t.Fatal(args, err)
	}
	d := xml.NewDecoder(strings.NewReader(s))
	for {
		if _, err := d.Token(); err == io.EOF {
			break
		} else if err != nil {
			t.Fatal(err, s)
		}
	}
	if strings.Contains(s, "NaN") || strings.Contains(s, "Inf") || strings.Contains(s, "dasharray") {
		t.Fatal(s)
	}
	for _, m := range regexp.MustCompile(` x="(-?[\d.]+)"(?: y="[^"]*" width="([\d.]+)")?`).FindAllStringSubmatch(s, -1) {
		x, _ := strconv.ParseFloat(m[1], 64)
		w, _ := strconv.ParseFloat(m[2], 64)
		if x < 0 || x+w > drawW {
			t.Fatal("outside the picture:", m[0], s)
		}
	}
	return s
}

func TestAmountsAreReadTheWayPeopleWriteThem(t *testing.T) {
	for in, want := range map[string]float64{"a=5": 5, "a=10,900": 10900, "a=1.234.567": 1234567, "a=3,5 GB": 3.5, "a=0.06 s": 0.06, "a=$12.50": 12.5, "a=%90": 90, "x=y=7": 7, "a=-4": -4, "a=1,234.5": 1234.5} {
		if a, err := readAmount(in); err != nil || a.n != want {
			t.Fatal(in, a, err)
		}
	}
	for _, bad := range []string{"a", "=5", "a=", "a=many"} {
		if _, err := readAmount(bad); err == nil {
			t.Fatal("accepted", bad)
		}
	}
}

func TestBars(t *testing.T) {
	s := drawn(t, "bar", "T", "grep <old>=10,900", "index & co=16", "none=0", "--mark", "index & co")
	if !strings.Contains(s, "grep &lt;old&gt;") || strings.Count(s, accent) != 1 || strings.Count(s, "<rect") != 3 {
		t.Fatal(s)
	}
	drawn(t, "bar", "T", "a=0", "b=0")
	drawn(t, "bar", "T", strings.Repeat("çok uzun ad ", 20)+"=1 "+strings.Repeat("birim", 20), "b=2")
}

func TestLines(t *testing.T) {
	drawn(t, "line", "T", "a=5", "b=5")
	drawn(t, "line", "T", "a=-5", "b=0", "c=9")
	l := []string{"line", "T"}
	for i := 0; i < 40; i++ {
		l = append(l, "gün "+strconv.Itoa(i)+"="+strconv.Itoa(1000+i*i%7))
	}
	if n := strings.Count(drawn(t, l...), "<circle"); n < 2 || n > 4 {
		t.Fatal(n)
	}
}

func TestFlows(t *testing.T) {
	s := drawn(t, "flow", "T", "User > Boss: asks", "Boss -> Coder", "Boss --> Tester", "Coder > Review", "Tester > Review", "Review > Boss: fix it", "User > Review")
	if strings.Count(s, "<rect") != 5 || !strings.Contains(s, "fix it") || !strings.Contains(s, "asks") {
		t.Fatal(s)
	}
	if s := drawn(t, "flow", "T", "a > b > c > d: end"); strings.Count(s, "<rect") != 4 {
		t.Fatal(s)
	}
	drawn(t, "flow", "T", "a > b", "b > a")
	drawn(t, "flow", "T", "a > b", "c > d", "e > f", "http://x.y:80/z > g")
}

func TestDrawSaysWhatIsWrong(t *testing.T) {
	for _, bad := range [][]string{{}, {"bar", "T"}, {"pie", "T", "a=1", "b=2"}, {"bar", "T", "a=1"}, {"bar", "T", "a=-1", "b=2"}, {"flow", "T", "a"}, {"flow", "T", "a > "}, {"flow", "T", "a > a"}, {"flow", "T", "r > 1", "r > 2", "r > 3", "r > 4", "r > 5"}} {
		if _, _, err := draw(bad); err == nil {
			t.Fatal("accepted", bad)
		}
	}
}

// Words of arrows that meet in one part, or that stand side by side, never lie on each other.
func TestWordsOfAFlowStayApart(t *testing.T) {
	word := regexp.MustCompile(`<text x="([\d.]+)" y="([\d.]+)" font-size="14" text-anchor="start"[^>]*>([^<]*)<`)
	for _, l := range [][]string{
		{"Files > Index: kept up to date", "Agent > Index: asks for a name"},
		{"A > D: the first long one here", "B > D: the second long one", "C > D: the third long one"},
		{"A > C: one", "A > D: two", "B > C: three", "B > D: four"},
		{"A > B: a very long word or two here", "A > C: another very long one here", "A > D: and the last one of them"},
	} {
		svg := drawn(t, append([]string{"flow", "T"}, l...)...)
		type said struct{ x, y, w float64 }
		var all []said
		for _, m := range word.FindAllStringSubmatch(svg, -1) {
			x, _ := strconv.ParseFloat(m[1], 64)
			y, _ := strconv.ParseFloat(m[2], 64)
			all = append(all, said{x, y, float64(len([]rune(html.UnescapeString(m[3])))) * 7.84})
		}
		if len(all) < 2 {
			t.Fatalf("%v: only %d words in %s", l, len(all), svg)
		}
		for i, a := range all {
			if a.x+a.w > drawW {
				t.Errorf("%v: words run out of the picture", l)
			}
			for _, b := range all[i+1:] {
				if a.y == b.y && a.x < b.x+b.w && b.x < a.x+a.w {
					t.Errorf("%v: words lie on each other", l)
				}
			}
		}
	}
}
