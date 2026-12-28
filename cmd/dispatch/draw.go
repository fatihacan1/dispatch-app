package main

import (
	"crypto/sha256"
	"errors"
	"fmt"
	"html"
	"math"
	"os"
	"path/filepath"
	"slices"
	"regexp"
	"strconv"
	"strings"
	"unicode"
)

const drawUsage = `usage: dispatch draw bar  "<title>" "<name>=<number>" ... [--mark "<name>"]     compare amounts (2 to 12)
       dispatch draw line "<title>" "<when>=<number>" ...                       one amount over time (2 to 40)
       dispatch draw flow "<title>" "<from> > <to>" "<from> > <to>: <words>" ... steps or how parts connect (up to 14 parts)
It saves a small picture and prints the line to put in your reply. A number may carry its unit: "Codex=58 ms".`

const (
	ink    = "var(--color-ink,#f2f2f2)"
	soft   = "var(--color-muted,#a1a1a6)"
	accent = "#ff8a4c"
	quiet  = "#5b5b61"
	drawW  = 440.0
)

type amount struct {
	name, shown string
	n           float64
}

var number = regexp.MustCompile(`-?\d[\d.,]*`)

// readAmount reads "name=58 ms". 10,900 is ten thousand nine hundred; 3,5 is three and a half.
func readAmount(s string) (amount, error) {
	i := strings.LastIndex(s, "=")
	if i < 1 {
		return amount{}, fmt.Errorf("%q needs the form name=number", s)
	}
	a := amount{name: strings.TrimSpace(s[:i]), shown: strings.TrimSpace(s[i+1:])}
	m := strings.TrimRight(number.FindString(a.shown), ".,")
	if a.name == "" || m == "" {
		return a, fmt.Errorf("%q needs the form name=number", s)
	}
	thousands := regexp.MustCompile(`^-?\d{1,3}(,\d{3})+(\.\d+)?$|^-?\d{1,3}(\.\d{3}){2,}$`)
	if thousands.MatchString(m) {
		if strings.Contains(m, ",") {
			m = strings.ReplaceAll(m, ",", "")
		} else {
			m = strings.ReplaceAll(m, ".", "")
		}
	} else {
		m = strings.Replace(m, ",", ".", 1)
	}
	n, err := strconv.ParseFloat(m, 64)
	if err != nil {
		return a, fmt.Errorf("%q is no number", a.shown)
	}
	a.n = n
	return a, nil
}

func readAmounts(l []string, most int) ([]amount, error) {
	if len(l) < 2 || len(l) > most {
		return nil, fmt.Errorf("give 2 to %d amounts", most)
	}
	var out []amount
	for _, s := range l {
		a, err := readAmount(s)
		if err != nil {
			return nil, err
		}
		out = append(out, a)
	}
	return out, nil
}

// clip keeps a text inside a width; a letter is a little over half as wide as it is high.
func clip(s string, w, size float64) string {
	most := int(w / (size * 0.56))
	if r := []rune(s); len(r) > most && most > 1 {
		return strings.TrimSpace(string(r[:most-1])) + "…"
	}
	return s
}

func words(x, y, size float64, anchor, fill, weight, s string) string {
	return fmt.Sprintf(`<text x="%.1f" y="%.1f" font-size="%.0f" text-anchor="%s" fill="%s" font-weight="%s">%s</text>`, x, y, size, anchor, fill, weight, html.EscapeString(s))
}

func svg(h float64, body string) string {
	return fmt.Sprintf(`<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 %.0f %.0f" width="%.0f" height="%.0f" font-family="Geist, 'Segoe UI', 'Helvetica Neue', Arial, sans-serif">%s</svg>`, drawW, h, drawW, h, body)
}

func drawBars(l []string, mark string) (string, error) {
	a, err := readAmounts(l, 12)
	if err != nil {
		return "", err
	}
	top, name, value := 0.0, 0.0, 0.0
	for _, x := range a {
		if x.n < 0 {
			return "", errors.New("bars show amounts from zero up; use line for numbers below zero")
		}
		top = math.Max(top, x.n)
		name = math.Max(name, float64(len([]rune(x.name)))*8.2)
		value = math.Max(value, float64(len([]rune(x.shown)))*8.4)
	}
	name, value = math.Min(name, 170)+12, math.Min(value, 110)+10
	room, row := drawW-name-value, 34.0
	var b strings.Builder
	for i, x := range a {
		y := 8 + float64(i)*row
		w := 2.0
		if top > 0 {
			w = math.Max(2, room*x.n/top)
		}
		fill := quiet
		if strings.EqualFold(x.name, mark) {
			fill = accent
		}
		b.WriteString(words(name-12, y+16, 14, "end", ink, "400", clip(x.name, name-12, 14)))
		fmt.Fprintf(&b, `<rect x="%.1f" y="%.1f" width="%.1f" height="20" rx="4" fill="%s"/>`, name, y+1, w, fill)
		b.WriteString(words(name+w+8, y+16, 14, "start", ink, "600", clip(x.shown, value, 14)))
	}
	return svg(float64(len(a))*row+10, b.String()), nil
}

func drawLine(l []string) (string, error) {
	a, err := readAmounts(l, 40)
	if err != nil {
		return "", err
	}
	low, high := math.Inf(1), math.Inf(-1)
	hi, lo := 0, 0
	for i, x := range a {
		if x.n > high {
			high, hi = x.n, i
		}
		if x.n < low {
			low, lo = x.n, i
		}
	}
	// From zero unless the numbers lie close together far away from it.
	base := math.Min(0, low)
	if low > 0 && low > high*0.6 {
		base = low - (high-low)*0.4
	}
	if high == base {
		high = base + 1
	}
	const left, right, up, down = 34.0, 406.0, 34.0, 184.0
	at := func(i int) (float64, float64) {
		return left + (right-left)*float64(i)/float64(len(a)-1), down - (down-up)*(a[i].n-base)/(high-base)
	}
	var b, path strings.Builder
	fmt.Fprintf(&b, `<line x1="%.0f" y1="%.0f" x2="%.0f" y2="%.0f" stroke="%s" stroke-width="1"/>`, left, down+8, right, down+8, quiet)
	for i := range a {
		x, y := at(i)
		fmt.Fprintf(&path, "%s%.1f %.1f", map[bool]string{true: "M", false: " L"}[i == 0], x, y)
	}
	fmt.Fprintf(&b, `<path d="%s" fill="none" stroke="%s" stroke-width="2.5" stroke-linejoin="round" stroke-linecap="round"/>`, path.String(), accent)
	// The first, the last, the highest and the lowest carry their number; more would run into each other.
	told := []float64{}
	for _, i := range []int{len(a) - 1, 0, hi, lo} {
		x, y := at(i)
		near := false
		for _, t := range told {
			near = near || math.Abs(t-x) < 62
		}
		if near {
			continue
		}
		told = append(told, x)
		fmt.Fprintf(&b, `<circle cx="%.1f" cy="%.1f" r="4" fill="%s"/>`, x, y, accent)
		b.WriteString(words(x, y-11, 14, "middle", ink, "600", clip(a[i].shown, 90, 14)))
		b.WriteString(words(x, down+27, 14, "middle", soft, "400", clip(a[i].name, 86, 14)))
	}
	return svg(222, b.String()), nil
}

type edge struct {
	from, to int
	say      string
}

func drawFlow(l []string) (string, error) {
	var names []string
	var edges []edge
	id := func(s string) int {
		for i, n := range names {
			if strings.EqualFold(n, s) {
				return i
			}
		}
		names = append(names, s)
		return len(names) - 1
	}
	for _, s := range l {
		say := ""
		s = strings.NewReplacer("-->", ">", "->", ">", "→", ">").Replace(s)
		parts := strings.Split(s, ">")
		last := len(parts) - 1
		if i := strings.LastIndex(parts[last], ": "); i > 0 {
			say, parts[last] = strings.TrimSpace(parts[last][i+2:]), parts[last][:i]
		}
		if last < 1 {
			return "", fmt.Errorf("%q needs the form from > to", s)
		}
		for i, p := range parts {
			if parts[i] = strings.TrimSpace(p); parts[i] == "" {
				return "", fmt.Errorf("%q needs a name on both sides of >", s)
			}
		}
		for i := 0; i < last; i++ {
			e := edge{from: id(parts[i]), to: id(parts[i+1])}
			if i == last-1 {
				e.say = say
			}
			if e.from != e.to {
				edges = append(edges, e)
			}
		}
	}
	if len(edges) == 0 {
		return "", errors.New("give at least one from > to")
	}
	if len(names) > 14 {
		return "", errors.New("at most 14 parts: draw what matters and say the rest")
	}
	// Each part stands below everything that leads to it; an arrow that leads back up does not count.
	back := make([]bool, len(edges))
	state := make([]int, len(names))
	var visit func(int)
	visit = func(n int) {
		state[n] = 1
		for i, e := range edges {
			if e.from == n {
				if state[e.to] == 1 {
					back[i] = true
				} else if state[e.to] == 0 {
					visit(e.to)
				}
			}
		}
		state[n] = 2
	}
	for i := range names {
		if state[i] == 0 {
			visit(i)
		}
	}
	level := make([]int, len(names))
	for range names {
		for i, e := range edges {
			if !back[i] && level[e.to] <= level[e.from] {
				level[e.to] = level[e.from] + 1
			}
		}
	}
	rows := [][]int{}
	for i := range names {
		for len(rows) <= level[i] {
			rows = append(rows, nil)
		}
		rows[level[i]] = append(rows[level[i]], i)
	}
	side := false
	for i, e := range edges {
		side = side || back[i] || level[e.to]-level[e.from] > 1
	}
	wide := drawW - 8
	if side {
		wide -= 44
	}
	const high, gap = 44.0, 40.0
	type box struct{ x, y, w float64 }
	at := make([]box, len(names))
	var b strings.Builder
	for r, row := range rows {
		if len(row) > 4 {
			return "", errors.New("more than 4 parts side by side do not fit; join some")
		}
		cell := wide / float64(len(row))
		for i, n := range row {
			w := math.Min(cell-12, math.Max(110, float64(len([]rune(names[n])))*8.4+28))
			at[n] = box{4 + cell*(float64(i)+0.5) - w/2, 6 + float64(r)*(high+gap), w}
		}
	}
	head := func(x, y, dx float64) {
		if dx == 0 {
			fmt.Fprintf(&b, `<path d="M%.1f %.1f l-5 -8 h10 z" fill="%s"/>`, x, y, soft)
		} else {
			fmt.Fprintf(&b, `<path d="M%.1f %.1f l8 -5 v10 z" fill="%s"/>`, x, y, soft)
		}
	}
	// Where arrows meet in one part, words stand where their own arrow starts. When one of those starts has more arrows, they are told together at the end.
	round := func(i int) bool { return back[i] || level[edges[i].to]-level[edges[i].from] > 1 }
	out, in, told := make([]int, len(names)), make([]int, len(names)), make([][]string, len(names))
	for i, e := range edges {
		if !round(i) {
			out[e.from]++
			in[e.to]++
		}
	}
	early := make([]bool, len(names))
	for n := range names {
		early[n] = in[n] > 1
	}
	for i, e := range edges {
		if !round(i) && e.say != "" && out[e.from] > 1 {
			early[e.to] = false
		}
	}
	// room is how wide words may be beside the arrow of a part before they reach the arrow of the next one.
	room := func(n int) float64 {
		row, x := rows[level[n]], at[n].x+at[n].w/2
		for i, o := range row {
			if o == n && i+1 < len(row) {
				return at[row[i+1]].x + at[row[i+1]].w/2 - x - 16
			}
		}
		return math.Min(200, drawW-x-12)
	}
	var said strings.Builder
	lane := 0.0
	for i, e := range edges {
		f, t := at[e.from], at[e.to]
		if round(i) {
			// Past other parts it goes round them, on the right.
			x := wide + 8 + math.Mod(lane, 3)*12
			lane++
			y1, y2 := f.y+high/2+6, t.y+high/2-6
			fmt.Fprintf(&b, `<path d="M%.1f %.1f H%.1f V%.1f H%.1f" fill="none" stroke="%s" stroke-width="1.5" stroke-linejoin="round"/>`, f.x+f.w, y1, x, y2, t.x+t.w+7, soft)
			head(t.x+t.w+1, y2, 1)
			if e.say != "" {
				said.WriteString(words(x-6, y2+(y1-y2)/2+5, 14, "end", soft, "400", clip(e.say, 130, 14)))
			}
			continue
		}
		x1, x2, y1, y2 := f.x+f.w/2, t.x+t.w/2, f.y+high, t.y
		mid := y1 + 12
		if early[e.to] {
			mid = y2 - 16
		}
		fmt.Fprintf(&b, `<path d="M%.1f %.1f V%.1f H%.1f V%.1f" fill="none" stroke="%s" stroke-width="1.5" stroke-linejoin="round"/>`, x1, y1, mid, x2, y2-7, soft)
		head(x2, y2-1, 0)
		if e.say != "" && early[e.to] {
			said.WriteString(words(x1+9, y1+17, 14, "start", soft, "400", clip(e.say, room(e.from), 14)))
		} else if e.say != "" && !slices.Contains(told[e.to], e.say) {
			told[e.to] = append(told[e.to], e.say)
		}
	}
	for n, l := range told {
		if len(l) > 0 {
			said.WriteString(words(at[n].x+at[n].w/2+9, at[n].y-9, 14, "start", soft, "400", clip(strings.Join(l, ", "), room(n), 14)))
		}
	}
	for i, n := range names {
		p := at[i]
		fmt.Fprintf(&b, `<rect x="%.1f" y="%.1f" width="%.1f" height="%.0f" rx="10" fill="var(--color-paper,#1c1c1e)" stroke="%s" stroke-width="1.5"/>`, p.x, p.y, p.w, high, quiet)
		b.WriteString(words(p.x+p.w/2, p.y+high/2+5, 14, "middle", ink, "500", clip(n, p.w-14, 14)))
	}
	return svg(float64(len(rows))*(high+gap)-gap+14, b.String()+said.String()), nil
}

func draw(args []string) (title, picture string, err error) {
	var rest []string
	mark := ""
	for i := 0; i < len(args); i++ {
		if args[i] == "--mark" && i+1 < len(args) {
			i++
			mark = args[i]
		} else if args[i] == "--help" || args[i] == "-h" {
			return "", "", errors.New(drawUsage)
		} else {
			rest = append(rest, args[i])
		}
	}
	if len(rest) < 3 {
		return "", "", errors.New(drawUsage)
	}
	title = strings.Join(strings.Fields(strings.NewReplacer("[", "(", "]", ")").Replace(rest[1])), " ")
	switch rest[0] {
	case "bar":
		picture, err = drawBars(rest[2:], mark)
	case "line":
		picture, err = drawLine(rest[2:])
	case "flow":
		picture, err = drawFlow(rest[2:])
	default:
		err = errors.New(drawUsage)
	}
	return title, picture, err
}

func runDraw(root string, args []string) {
	title, picture, err := draw(args)
	fatal(err)
	who := os.Getenv("DISPATCH_AGENT")
	if who == "" || who != filepath.Base(who) || strings.Contains(who, "..") {
		who = "boss"
	}
	name := strings.Trim(strings.Map(func(r rune) rune {
		if r < 128 && (unicode.IsLetter(r) || unicode.IsDigit(r)) {
			return unicode.ToLower(r)
		}
		return '-'
	}, title), "-")
	if len(name) > 40 {
		name = name[:40]
	}
	dir := filepath.Join(root, "outputs", who)
	fatal(os.MkdirAll(dir, 0755))
	file, err := filepath.Abs(filepath.Join(dir, fmt.Sprintf("%s-%.4x.svg", name, sha256.Sum256([]byte(picture)))))
	fatal(err)
	fatal(os.WriteFile(file, []byte(picture), 0644))
	fmt.Printf("Put this line on its own in your reply (to the user, or in your report to your lead):\n![%s](%s)\n", title, filepath.ToSlash(file))
}
