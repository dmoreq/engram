Output assets/demo.gif

Set Shell "zsh"
Set FontSize 15
Set Width 1100
Set Height 620
Set Padding 20
Set Theme "Catppuccin Mocha"
Set TypingSpeed 35ms

Hide
Type 'export PATH="$PWD/target/release:$PATH" PS1="$ "'
Enter
Sleep 200ms
Type "clear"
Enter
Sleep 300ms
Show

Type "eg build"
Enter
Sleep 1.5s

Type 'eg search "read bounded"'
Enter
Sleep 2s

Type "eg context read_bounded"
Enter
Sleep 2.5s

Type "eg reuse --judge src/query/reuse/judge/veto.rs"
Enter
Sleep 2s

Type "eg dashboard"
Enter
Sleep 2.5s
Type "q"
Sleep 500ms
