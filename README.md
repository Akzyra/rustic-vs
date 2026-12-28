<!-- markdownlint-disable-next-line heading-style -->
Rustic
![status](https://img.shields.io/badge/Status-Mockup-red?style=for-the-badge)
[![license](https://img.shields.io/github/license/akzyra/rustic-vs?style=for-the-badge)](LICENSE)
===========

Basic instance and mod manager for Vintage Story.  
Redone twice because I cannot decide what is good.

> `Commits prefixed with the robot emoji 🤖 are written in larger parts with AI: complex changes, refactoring, fixes, tests, etc.`  
> **AI usage:** I strongly use AI since it is a helpful tool and this would never get finished otherwise. <sup>(see gap may-25 to aug-26...)</sup>  
> This project is not vibe-coded or slop. I try very hard and review all commits.  
> Claude is just better than me in "best practice Rust" 🤷‍♂️  


## Features

- [x] compact and customizable tab layout, side by side, whatevery you want
- [x] VS Newsfeed from RSS
  + _GIFs do not play due to memory and lag issues, video cannot be shown_
- [x] Install and manage multiple VS versions
- [ ] Manage multiple instances, each standalone with its mods and configs
  + [x] create new instances
  + [x] edit functions:
    * [x] Rustic: change display name and used install
    * [x] Vintage Story: basic control for size/resolution, display warnings on unexpected values
  + [ ] basic mod management
- [ ] ModDB downloads
  + [ ] basic downloads
  + [ ] download required deps
  + [ ] update or change version of mods


## Screenshots

<a href="screenshot.png">
  <img alt="compact egui rework" src="screenshot.png" width="400"/>
</a>
<a href="screenshot_tables.png">
  <img alt="install and instance tables with details" src="screenshot_tables.png" width="400"/>
</a>

<a href="screenshot_add.png">
  <img alt="forms to add new installs and instances" src="screenshot_add.png" width="400"/>
</a>




## Thanks to

- [egui](https://github.com/emilk/egui) is a great and compact immediate mode GUI
- [Freya](https://github.com/marc2332/freya) is a very cool Rust UI, just not what I feel is right for Rustic
- [inno](https://github.com/russellbanks/inno) avoids having to run installers, no registry pollution

## License

[MIT License](./LICENSE) - Copyright (c) 2026 Akzyra
