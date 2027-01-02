"""A .torrent file's magnet link: `python3 tools/magnet.py <file>`."""
import hashlib, sys, urllib.parse


def end(data, at):
    """Where the bencoded value at `at` ends."""
    if data[at : at + 1] == b"i":
        return data.index(b"e", at) + 1
    if data[at : at + 1] in (b"l", b"d"):
        at += 1
        while data[at : at + 1] != b"e":
            at = end(data, at)
        return at + 1
    colon = data.index(b":", at)
    return colon + 1 + int(data[at:colon])


data = open(sys.argv[1], "rb").read()
at = data.index(b"4:info") + 6
link = "magnet:?xt=urn:btih:" + hashlib.sha1(data[at : end(data, at)]).hexdigest()
if b"8:announce" in data:
    at = data.index(b"8:announce") + 10
    colon = data.index(b":", at)
    link += "&tr=" + urllib.parse.quote(data[colon + 1 : end(data, at)].decode(), safe="")
print(link)
