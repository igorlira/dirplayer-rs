#!/usr/bin/env python3
"""Generate a self-authored SWF7: red, green and blue 20px-square frames."""
from pathlib import Path
import struct

class Bits:
    def __init__(self): self.bits = []
    def put(self, value, count):
        self.bits.extend((value >> i) & 1 for i in range(count - 1, -1, -1))
    def data(self):
        bits = self.bits + [0] * (-len(self.bits) % 8)
        return bytes(sum(bits[i+j] << (7-j) for j in range(8)) for i in range(0,len(bits),8))

def rect():
    b = Bits(); b.put(10,5)
    for value in [0,400,0,400]: b.put(value,10)
    return b.data()

def tag(kind, data=b''):
    if len(data) < 63: return struct.pack('<H', kind << 6 | len(data)) + data
    return struct.pack('<HI', kind << 6 | 63, len(data)) + data

def shape(number, color):
    b = Bits(); b.put(1,4); b.put(0,4)
    b.put(3,6); b.put(1,5); b.put(0,1); b.put(0,1); b.put(1,1)
    for vertical,delta in [(0,400),(1,400),(0,-400),(1,-400)]:
        b.put(1,1); b.put(1,1); b.put(8,4); b.put(0,1); b.put(vertical,1); b.put(delta,10)
    b.put(0,6)
    return tag(2,struct.pack('<H',number)+rect()+bytes([1,0,*color,0])+b.data())

body = rect()+struct.pack('<HH',30 << 8,3)
for i,color in enumerate([(255,0,0),(0,255,0),(0,0,255)],1): body += shape(i,color)
for i in range(1,4):
    if i > 1: body += tag(5,struct.pack('<HH',i-1,1))
    body += tag(4,struct.pack('<HH',i,1)+bytes([0]))+tag(1)
body += tag(0)
Path(__file__).with_name('poster-frames.swf').write_bytes(b'FWS'+bytes([7])+struct.pack('<I',len(body)+8)+body)
