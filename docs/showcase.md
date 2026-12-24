# Showcase

Real program output, generated offline with no network and no keys. The data is invented and keeps the real upstream layout.

```sh
docs/showcase/make-screenshots.sh           # both stages
docs/showcase/make-screenshots.sh --text    # run the command (needs cargo)
docs/showcase/make-screenshots.sh --render  # SVG and PNG (needs rsvg-convert, from librsvg)
```

## Generation by fuel from an invented dashboard response

```sh
cargo run -q --example showcase
```

![Generation by fuel from an invented dashboard response](showcase/showcase.png)
