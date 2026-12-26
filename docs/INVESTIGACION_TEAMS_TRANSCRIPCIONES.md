# Nombres de Teams desde su transcripción (investigación, 2026-12-16)

Pedido por el dueño: nombres de hablante «como Teams». Fase 3 del plan de hablantes (fases 1 y 2: motor
community-1 y «Voces conocidas», ver `INVESTIGACION_DIARIZACION.md`). Solo investigación: nada hecho en código.

**Veredicto:** viable técnicamente con cuentas de trabajo, pero solo si el administrador de TI concede un permiso.
No viable con cuentas personales (outlook.com).

## Qué ofrece Microsoft Graph (documentación oficial leída el 2026-12-16)

- `GET /me/onlineMeetings?$filter=JoinWebUrl eq '<joinUrl del evento>'` localiza la reunión
  ([Get onlineMeeting](https://learn.microsoft.com/en-us/graph/api/onlinemeeting-get?view=graph-rest-1.0)).
  Permiso delegado `OnlineMeetings.Read`, sin consentimiento de administrador.
- `GET /me/onlineMeetings/{id}/transcripts` y `.../transcripts/{tid}/content` (`text/vtt` con `<v Nombre>`)
  ([List transcripts](https://learn.microsoft.com/en-us/graph/api/onlinemeeting-list-transcripts?view=graph-rest-1.0),
  [Get callTranscript](https://learn.microsoft.com/en-us/graph/api/calltranscript-get?view=graph-rest-1.0)).
  Permiso delegado `OnlineMeetingTranscript.Read.All`: **requiere consentimiento de administrador**
  ([referencia de permisos](https://learn.microsoft.com/en-us/graph/permissions-reference)). Vale para el organizador
  y para los invitados. Cuentas personales: no soportado.
- La transcripción tiene que haberse activado en la reunión. El inquilino puede apagar el acceso por Graph
  (403 `GraphAccessToTranscriptsDisabled`) o la atribución de hablantes (403 `SpeakerAttributionNotAllowed`)
  ([visión general](https://learn.microsoft.com/en-us/microsoftteams/platform/graph-api/meeting-transcripts/overview-transcripts)).
- Los avisos de cambio necesitan un webhook público: no sirven para una app de escritorio. Se consulta al pulsar.

## Flujo propuesto, si el dueño lo quiere más adelante

1. Botón «Traer nombres de Teams» solo en reuniones vinculadas a un evento de Teams de una cuenta de trabajo.
2. Consentimiento aparte (no se toca el del calendario). Sin aprobación de TI: «Tu administrador tiene que aprobar
   este permiso», con el enlace de consentimiento (`cal_oauth.rs` ya reconoce `AADSTS90094` / `AADSTS65001`).
3. Bajar el VTT, cruzar por tiempo con las líneas de Folio y **proponer** el nombre de cada «Hablante N»
   (el usuario confirma). Los nombres confirmados alimentan «Voces conocidas».
4. En la libreta cifrada solo los nombres (y el VTT si el usuario lo acepta). El permiso es amplio (todas las
   transcripciones del usuario): decirlo en el texto.

## Sin verificar

Licencias (no se encontró que pida Teams Premium ni Copilot, pero tampoco una página que lo descarte), cuánto tarda en
aparecer la transcripción, y una prueba contra un inquilino real.
