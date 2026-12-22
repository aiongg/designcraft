# Object libraries

A library is a file of objects to use again: each item holds one object, or several that are placed together, with their text, styles, swatches and pictures. The file ends in `.dclib`. Several libraries can be open; one of them is in front.

## Commands

| Command | What it does |
|---|---|
| `library.new`, `library.open` | Create a library, or open one from its file or its text. Both put it in front and answer its number, `library`. |
| `library.libraries`, `library.activate`, `library.close` | List the open libraries, bring one to the front, close one. |
| `library.save`, `library.json` | Give a library in memory a file, or get its text. |
| `library.add`, `library.addPage`, `library.addFile` | Add the selection, the objects of a page (together or one by one) or a snippet file. |
| `library.list` | The items, in any order and with any filter. |
| `library.setInfo`, `library.update` | Change the name, description and type of an item, or replace its objects with the selection. |
| `library.copy`, `library.remove` | Copy or move items to another open library, or delete them. |
| `library.place` | Place items in the document, in one step. |
| `library.exportItem` | Write an item as a snippet file. |
| `library.thumbnail`, `library.bounds` | The picture of an item, and the size of items on the spread. |

The [command reference](user/reference/commands.md) has their parameters. Without `library` a command acts on the library in front. Items are named by `item` (an id), `items` (several) or `index` (the place in the library).

```json
{"command":"library.open","params":{"path":"/work/brand.dclib"}}
{"command":"library.addPage","params":{"page":"1","separate":true}}
{"command":"library.list","params":{"sort":"name","filter":{"rows":[{"category":"type","value":"image"}]}}}
{"command":"library.place","params":{"items":["9f2c41d07be35a86"],"x":72,"y":72}}
```

`library.place` with `parent`, the number of a structure element, puts the objects that have an XML tag into that element, in the same step.

## Saving

A library with a file is written at every change, whole or not at all: a write that fails leaves the file and the open library as they were. These changes can't be undone, and the commands ask nothing first. Placing an item is an edit of the document and can be undone.

- **Read-only**: a library whose file or folder can't be written, or is outside the write roots of an agent, opens and can be placed from. Changing it is refused.
- **Changed by another program**: a file that isn't as DesignCraft read or wrote it last is not overwritten, and the change is refused. `library.open` with the same path loads what the file holds now. A file that was deleted is written again.
- **In memory**: `library.new` without a path, and `library.open` with `json`. `library.libraries` says `unsaved` once such a library has changed.

## The file

JSON text:

```json
{
  "format": "designcraft-library",
  "version": 2,
  "id": "0f3a…",
  "items": [
    {
      "id": "9f2c41d07be35a86",
      "name": "Logo",
      "description": "Primary mark",
      "type": "image",
      "typeSet": true,
      "created": 1797940800000,
      "modified": 1797940800000,
      "objects": 1,
      "xml": false,
      "thumb": "iVBORw0…",
      "snippet": "…"
    }
  ]
}
```

- `snippet` is a DesignCraft document in base64 whose first spread has the objects.
- `type` is `geometry`, `image`, `text`, `grouped`, `page` or `mixed`; `typeSet` says that the user chose it. `created` and `modified` are milliseconds since 1970. `thumb` is a PNG in base64, at most 256 pixels wide and high.
- `type`, `objects` and `xml` are read from the snippet when they are missing. `typeSet`, `created`, `modified` and `thumb` can be left out.
- A file without `version` is of version 1: `{"items": [{"name", "description", "snippet"}]}`. It opens as it is and becomes version 2 at the first change. A DesignCraft that knows only version 1 opens a version 2 file too, and leaves out what it doesn't know when it saves.
- A file of a later version is refused. An item whose snippet can't be read stays in the library with its `problem`, and the other items work.

Limits: 10,000 items in a library, 64 MB for the objects of a new item, 255 characters for a name and 4,096 for a description.
