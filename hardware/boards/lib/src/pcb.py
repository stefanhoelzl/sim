"""Writes the board's file. It runs in KiCad's own Python, which alone has `pcbnew`: `layout.py` starts it with a JSON
file that says what lies where.
"""

import json
import pathlib
import sys

import pcbnew  # ty: ignore[import-not-found]

MM = pcbnew.FromMM


def main(source: str, target: str) -> None:
    """Builds the board: its outline and holes, the parts with their nets, and the two planes."""
    plan = json.loads(pathlib.Path(source).read_text(encoding="utf-8"))
    board = pcbnew.CreateEmptyBoard()
    board.SetCopperLayerCount(4)
    edge = plan["edge"]
    outline = pcbnew.PCB_SHAPE(board, pcbnew.SHAPE_T_RECT)
    outline.SetStart(pcbnew.VECTOR2I(MM(-edge), MM(-edge)))
    outline.SetEnd(pcbnew.VECTOR2I(MM(edge), MM(edge)))
    outline.SetLayer(pcbnew.Edge_Cuts)
    outline.SetWidth(MM(0.1))
    board.Add(outline)
    nets = {}
    for name in sorted({n for part in plan["parts"] for n in part["nets"].values()}):
        nets[name] = pcbnew.NETINFO_ITEM(board, name)
        board.Add(nets[name])
    for part in plan["parts"]:
        path = pathlib.Path(part["file"])
        land = pcbnew.FootprintLoad(str(path.parent), path.stem)
        land.SetReference(part["ref"])
        land.SetValue(part["value"])
        # no part's name or value is drawn, on the silkscreen or beside it: the names are ours, not a fab's
        land.Reference().SetVisible(aVisible=False)
        land.Value().SetVisible(aVisible=False)
        for text in [g for g in land.GraphicalItems() if g.GetClass() == "PCB_TEXT" and "${" in g.GetText()]:
            land.Remove(text)
        land.SetPosition(pcbnew.VECTOR2I(MM(part["x"]), MM(part["y"])))
        land.SetOrientationDegrees(part["turn"])
        if part["model"]:
            shape = land.Models()[0]
            shape.m_Filename, turn, down = part["model"]
            shape.m_Rotation = pcbnew.VECTOR3D(0, 0, turn)
            shape.m_Offset = pcbnew.VECTOR3D(0, -down, 0)
        for pad in land.Pads():
            if pad.GetNumber() in part["nets"]:
                pad.SetNet(nets[part["nets"][pad.GetNumber()]])
        board.Add(land)
    _copper(board, source, nets)
    for order, plane in enumerate(plan["planes"]):
        zone = pcbnew.ZONE(board)
        zone.SetLayer(board.GetLayerID(plane["layer"]))
        zone.SetNet(nets[plane["net"]])
        zone.SetAssignedPriority(order)
        zone.SetLocalClearance(MM(plane["clearance"]))
        corners = pcbnew.VECTOR_VECTOR2I()
        for x, y in plane["outline"]:
            corners.append(pcbnew.VECTOR2I(MM(x), MM(y)))
        zone.AddPolygon(corners)
        board.Add(zone)
    _words(board, plan["texts"])
    inner = pcbnew.PCB_SHAPE(board, pcbnew.SHAPE_T_POLY)
    inner.SetPolyPoints([pcbnew.VECTOR2I(MM(x), MM(y)) for x, y in plan["inner"]])
    inner.SetLayer(pcbnew.User_1)
    board.Add(inner)
    pcbnew.ZONE_FILLER(board).Fill(board.Zones())
    pcbnew.SaveBoard(target, board)


def _words(board: pcbnew.BOARD, lines: list[dict[str, str | float]]) -> None:
    """The silkscreen's words, each line about its middle."""
    for line in lines:
        text = pcbnew.PCB_TEXT(board)
        text.SetText(line["text"])
        text.SetLayer(pcbnew.F_SilkS)
        text.SetPosition(pcbnew.VECTOR2I(MM(line["x"]), MM(line["y"])))
        text.SetTextSize(pcbnew.VECTOR2I(MM(line["size"]), MM(line["size"])))
        text.SetTextThickness(MM(float(line["size"]) * 0.15))
        board.Add(text)


def _copper(board: pcbnew.BOARD, source: str, nets: dict[str, pcbnew.NETINFO_ITEM]) -> None:
    """What the layouts bring: their tracks, vias, and copper areas."""
    plan = json.loads(pathlib.Path(source).read_text(encoding="utf-8"))
    for track in plan["tracks"]:
        piece = _track(board, [track["start"], track["end"]], track["width"], track["layer"])
        piece.SetNet(nets[track["net"]])
        board.Add(piece)
    for via in plan["vias"]:
        hole = pcbnew.PCB_VIA(board)
        hole.SetPosition(pcbnew.VECTOR2I(MM(via["at"][0]), MM(via["at"][1])))
        hole.SetWidth(MM(via["size"]))
        hole.SetDrill(MM(via["drill"]))
        hole.SetNet(nets[via["net"]])
        board.Add(hole)
    for area in plan["zones"]:
        zone = pcbnew.ZONE(board)
        zone.SetLayer(board.GetLayerID(area["layer"]))
        zone.SetNet(nets[area["net"]])
        zone.SetAssignedPriority(area["priority"])
        gap, thinnest, thermal, spoke = area["fill"]
        zone.SetLocalClearance(MM(gap))
        zone.SetMinThickness(MM(thinnest))
        zone.SetThermalReliefGap(MM(thermal))
        zone.SetThermalReliefSpokeWidth(MM(spoke))
        corners = pcbnew.VECTOR_VECTOR2I()
        for x, y in area["points"]:
            corners.append(pcbnew.VECTOR2I(MM(x), MM(y)))
        zone.AddPolygon(corners)
        board.Add(zone)


def _track(board: pcbnew.BOARD, ends: list[list[float]], width: float, layer: str) -> pcbnew.PCB_TRACK:
    """A piece of a layout's copper."""
    piece = pcbnew.PCB_TRACK(board)
    piece.SetStart(pcbnew.VECTOR2I(MM(ends[0][0]), MM(ends[0][1])))
    piece.SetEnd(pcbnew.VECTOR2I(MM(ends[1][0]), MM(ends[1][1])))
    piece.SetWidth(MM(width))
    piece.SetLayer(board.GetLayerID(layer))
    return piece


main(*sys.argv[1:])
