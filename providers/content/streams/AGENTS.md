# areyto-content-streams

Used by the video and audio Guatiao outputs. `Settings::in_order` validates and sorts the
settings at construction. `describe`, `offers`, `listing` and `make` implement the output
contract for a content type through its `Lent` loan. `page` describes the file and its
tracks. The node keeps the file index and the pieces. A making owns only its run and input.