package com.nuvio.tv.ui.components

import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.Dialog
import androidx.tv.material3.Text
import com.nuvio.tv.model.PairInputPayload
import com.nuvio.tv.model.PairServerInfo
import com.nuvio.tv.ui.theme.NuvioColors
import com.nuvio.tv.util.QrCodeGenerator

@Composable
fun QrPairingDialog(
    title: String,
    subtitle: String,
    pairInfo: PairServerInfo?,
    lastReceived: PairInputPayload?,
    onDismiss: () -> Unit,
) {
    val qrBitmap = remember(pairInfo?.pairUrl) {
        pairInfo?.pairUrl?.let { QrCodeGenerator.generateImageBitmap(it, 340) }
    }

    Dialog(onDismissRequest = onDismiss) {
        Column(
            modifier = Modifier
                .width(560.dp)
                .clip(RoundedCornerShape(18.dp))
                .background(NuvioColors.BgSurface)
                .border(1.5.dp, NuvioColors.BorderSubtle, RoundedCornerShape(18.dp))
                .padding(24.dp),
            verticalArrangement = Arrangement.spacedBy(16.dp),
        ) {
            Text(text = title, fontSize = 22.sp, fontWeight = FontWeight.Bold, color = NuvioColors.TextPrimary)
            Text(text = subtitle, fontSize = 14.sp, color = NuvioColors.TextSecondary)

            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(20.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Box(
                    modifier = Modifier
                        .size(196.dp)
                        .clip(RoundedCornerShape(12.dp))
                        .background(Color.White)
                        .padding(8.dp),
                    contentAlignment = Alignment.Center,
                ) {
                    if (qrBitmap != null) {
                        Image(bitmap = qrBitmap, contentDescription = "LAN QR Code", modifier = Modifier.fillMaxSize())
                    } else {
                        Text(text = "Starting...", color = Color.Black, fontSize = 13.sp)
                    }
                }

                Column(modifier = Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                    Text(
                        text = "1. Connect your phone to the same Wi-Fi network as this TV.",
                        fontSize = 13.sp,
                        color = NuvioColors.TextPrimary,
                    )
                    Text(
                        text = "2. Scan the QR code or open:",
                        fontSize = 13.sp,
                        color = NuvioColors.TextPrimary,
                    )
                    Text(
                        text = pairInfo?.pairUrl ?: "Starting LAN server...",
                        fontSize = 14.sp,
                        fontWeight = FontWeight.Bold,
                        color = NuvioColors.Accent,
                    )
                    Text(
                        text = "3. Paste your Addon manifest URL, WebDAV link, or Watch Party code on your phone.",
                        fontSize = 13.sp,
                        color = NuvioColors.TextSecondary,
                    )
                    if (lastReceived != null) {
                        Text(
                            text = "Received (${lastReceived.kind}): ${lastReceived.value}",
                            fontSize = 12.sp,
                            color = NuvioColors.Success,
                            fontWeight = FontWeight.SemiBold,
                        )
                    }
                }
            }

            Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) {
                TvActionButton(text = "Close", onClick = onDismiss, primary = true)
            }
        }
    }
}
